//! Listening TCP ports: which ones a project's processes hold, and whether a
//! port from its previous run is taken when it starts again.
//! What a run listened on is kept in memory for this app session only.
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::{BTreeSet, HashMap};

pub use crate::platform::Listener;

/// The listeners owned by `pids`, sorted by port.
pub fn held_by(listeners: &[Listener], pids: &[u32]) -> Vec<Listener> {
    let mut held: Vec<_> = listeners
        .iter()
        .filter(|l| pids.contains(&l.pid))
        .copied()
        .collect();
    held.sort_by_key(|l| (l.port, l.pid));
    held
}

/// Sorted, without repeats: a port is often held on both IPv4 and IPv6.
pub fn numbers(held: &[Listener]) -> Vec<u16> {
    let mut ports: Vec<_> = held.iter().map(|l| l.port).collect();
    ports.dedup();
    ports
}

#[derive(Default)]
struct Run {
    session: String,
    ports: BTreeSet<u16>,
    pids: BTreeSet<u32>,
}

/// The ports of each project's latest run that listened on any.
#[derive(Default)]
pub struct PortMemory(Mutex<HashMap<String, Run>>);

impl PortMemory {
    /// Adds to the run's ports, so one closed before the end is still remembered.
    /// A new session replaces the previous run.
    pub fn record(&self, project_id: &str, session_id: &str, held: &[Listener]) {
        let mut runs = self.0.lock();
        let run = runs.entry(project_id.into()).or_default();
        if run.session != session_id {
            *run = Run {
                session: session_id.into(),
                ..Run::default()
            };
        }
        run.ports.extend(held.iter().map(|l| l.port));
        run.pids.extend(held.iter().map(|l| l.pid));
    }

    /// The run's ports and the processes that held them.
    pub fn recall(&self, project_id: &str) -> Option<(Vec<u16>, Vec<u32>)> {
        let runs = self.0.lock();
        let run = runs.get(project_id)?;
        Some((
            run.ports.iter().copied().collect(),
            run.pids.iter().copied().collect(),
        ))
    }

    pub fn forget(&self, project_id: &str) {
        self.0.lock().remove(project_id);
    }
}

/// The listeners on `ports` that belong to a process outside `own`.
fn held_elsewhere(listeners: &[Listener], ports: &[u16], own: &[u32]) -> Vec<Listener> {
    let mut held: Vec<_> = listeners
        .iter()
        .filter(|l| ports.contains(&l.port) && !own.contains(&l.pid))
        .copied()
        .collect();
    held.sort_by_key(|l| (l.port, l.pid));
    held.dedup();
    held
}

/// A port taken by a process outside the project. The frontend words the notice
/// in the interface language; `process` is `None` when the name is unknown.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PortHolder {
    pub port: u16,
    pub pid: u32,
    pub process: Option<String>,
}

fn describe(held: &[Listener], name: impl Fn(u32) -> Option<String>) -> Vec<PortHolder> {
    held.iter()
        .map(|l| PortHolder {
            port: l.port,
            pid: l.pid,
            process: name(l.pid),
        })
        .collect()
}

/// The warning to show when a project starts, if a port of `ports` is taken by
/// a process outside `own`. `None` also covers a failed read of the port table:
/// the warning is advisory, and the project starts either way.
pub fn in_use_warning(ports: &[u16], own: &[u32]) -> Option<Vec<PortHolder>> {
    let listeners = listeners().ok()?;
    let held = held_elsewhere(&listeners, ports, own);
    if held.is_empty() {
        return None;
    }
    let names = process_names();
    Some(describe(&held, |pid| names.get(&pid).cloned()))
}

fn process_names() -> HashMap<u32, String> {
    crate::platform::process_table()
        .into_iter()
        .map(|p| (p.pid, p.name))
        .collect()
}

/// Every listening TCP socket on the machine, IPv4 and IPv6.
pub fn listeners() -> std::io::Result<Vec<Listener>> {
    crate::platform::ports().listening()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(port: u16, pid: u32) -> Listener {
        Listener { port, pid }
    }

    #[test]
    fn a_project_gets_sorted_unique_ports_of_its_own_processes() {
        let all = [
            at(8080, 1),
            at(5173, 2),
            at(5173, 2),
            at(3000, 9),
            at(5173, 1),
        ];
        let held = held_by(&all, &[1, 2]);
        assert_eq!(numbers(&held), [5173, 8080]);
        assert!(held_by(&all, &[4]).is_empty());
    }

    #[test]
    fn a_run_adds_ports_and_a_new_run_replaces_them() {
        let memory = PortMemory::default();
        assert!(memory.recall("p").is_none());
        memory.record("p", "first", &[at(5173, 1)]);
        memory.record("p", "first", &[at(8080, 2)]);
        assert_eq!(memory.recall("p"), Some((vec![5173, 8080], vec![1, 2])));
        memory.record("p", "second", &[at(3000, 3)]);
        assert_eq!(memory.recall("p"), Some((vec![3000], vec![3])));
        memory.forget("p");
        assert!(memory.recall("p").is_none());
    }

    #[test]
    fn only_remembered_ports_held_outside_the_project_count() {
        let all = [at(5173, 1234), at(5173, 7), at(3000, 1234), at(8080, 7)];
        assert_eq!(held_elsewhere(&all, &[5173, 8080], &[7]), [at(5173, 1234)]);
        assert!(held_elsewhere(&all, &[8080], &[7]).is_empty());
    }

    #[test]
    fn the_warning_names_the_process_or_falls_back() {
        let name = |pid| (pid == 1234).then(|| "node.exe".to_string());
        let holder = |port, pid, process: Option<&str>| PortHolder {
            port,
            pid,
            process: process.map(str::to_string),
        };
        assert_eq!(
            describe(&[at(5173, 1234)], name),
            [holder(5173, 1234, Some("node.exe"))]
        );
        assert_eq!(
            describe(&[at(5173, 1234), at(3000, 8)], name),
            [holder(5173, 1234, Some("node.exe")), holder(3000, 8, None)]
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_socket_in_this_process_is_listed_for_both_families() {
        let v4 = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let v6 = std::net::TcpListener::bind("[::1]:0").unwrap();
        let me = std::process::id();
        let held = held_by(&listeners().unwrap(), &[me]);
        for socket in [&v4, &v6] {
            let port = socket.local_addr().unwrap().port();
            assert!(held.contains(&at(port, me)), "{port} not in {held:?}");
        }
    }
}
