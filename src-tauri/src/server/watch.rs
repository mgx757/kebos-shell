//! The live views: one `ssh` that stays open while the page shows the
//! overview or follows a log, instead of a new login for each reading.
//!
//! The script's work runs in the background on the server while its shell
//! waits on standard input. When `ssh` ends here, for whatever reason, that
//! input ends, and the shell stops the work: nothing is left running there.
use super::*;
use parking_lot::Mutex;
use std::{
    io::{BufRead, BufReader},
    process::{ChildStderr, ChildStdin, ChildStdout},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, RecvTimeoutError},
        Arc,
    },
};

/// Log lines wait this long, to be sent together.
const BATCH: Duration = Duration::from_millis(250);
/// Lines sent at once; a log that prints more in one batch loses the oldest.
const MAX_BATCH: usize = 500;
const MAX_LINE: u64 = 64 * 1024;
/// Text between two marks of the overview.
const MAX_SECTION: usize = 1024 * 1024;
/// The overview comes every 3 seconds; ssh itself gives up on a dead line
/// after 30.
const SILENCE: Duration = Duration::from_secs(45);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "view", deny_unknown_fields)]
pub enum Live {
    Overview,
    Logs {
        target: Option<Target>,
        priority: Priority,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", tag = "event")]
pub enum Event {
    Overview {
        overview: Box<Overview>,
    },
    Lines {
        lines: Vec<String>,
    },
    /// Nothing more comes. Not sent when the page stopped it.
    Ended {
        code: &'static str,
        message: String,
    },
}

struct Watch {
    id: u64,
    child: Child,
    /// Held open: the server's end of the work.
    input: Option<ChildStdin>,
}

impl Watch {
    fn end(mut self) -> Option<i32> {
        let _ = self.child.kill();
        self.child.wait().ok()?.code()
    }
}

/// The live view that is open, at most one: a new one ends the one before, so
/// a page that went away without saying so leaves no more than that.
#[derive(Clone, Default)]
pub struct Watches {
    current: Arc<Mutex<Option<Watch>>>,
    next: Arc<AtomicU64>,
}

impl Watches {
    /// Takes the watch out, if it is still this one.
    fn take(&self, id: u64) -> Option<Watch> {
        let mut current = self.current.lock();
        if current.as_ref().is_some_and(|w| w.id == id) {
            current.take()
        } else {
            None
        }
    }

    pub fn stop(&self, id: u64) {
        if let Some(watch) = self.take(id) {
            watch.end();
        }
    }
}

/// Read again every tick.
fn fast() -> Vec<(&'static str, String)> {
    [
        ("uptime", "cat /proc/uptime"),
        ("load", "cat /proc/loadavg"),
        ("memory", "cat /proc/meminfo"),
        ("cpu2", "head -n 1 /proc/stat"),
        ("net2", "cat /proc/net/dev"),
    ]
    .map(|(name, command)| (name, command.to_owned()))
    .into()
}

/// Read every tenth tick, about twice a minute.
fn slow() -> Vec<(&'static str, String)> {
    [
        ("system", "uname -s"),
        ("host", "hostname 2>/dev/null || cat /etc/hostname"),
        (
            "os",
            "(. /etc/os-release && echo \"$PRETTY_NAME\") 2>/dev/null",
        ),
        ("kernel", "uname -r"),
        (
            "cores",
            "nproc 2>/dev/null || grep -c '^processor' /proc/cpuinfo",
        ),
        // Local disks only: a network share that is gone would hang df.
        ("disks", "df -P -k -l 2>/dev/null || df -P -k 2>/dev/null"),
        ("logins", "last -n 5 -w 2>/dev/null"),
        ("services", SERVICES),
        ("containers", CONTAINERS),
        ("reboot", "test -e /var/run/reboot-required"),
    ]
    .map(|(name, command)| (name, command.to_owned()))
    .into()
}

/// Ends a process and everything under it.
const STOP: &str = "stop() {\nset -- $1 $(cat /proc/$1/task/*/children 2>/dev/null || pgrep -P $1 2>/dev/null)\nkill $1 2>/dev/null\nshift\nfor c in \"$@\"; do stop $c; done\n}\n";

pub(super) fn live_script(mark: &str, live: &Live) -> AppResult<String> {
    let work = match live {
        Live::Overview => format!(
            // The second reading comes after a second, for the first CPU figure.
            "i=0\nwhile :; do\nif [ $((i % 10)) -eq 0 ]; then\n{}fi\n{}printf '\\n{mark} tick\\n'\nif [ $i -eq 0 ]; then sleep 1; else sleep 3; fi\ni=$((i + 1))\ndone",
            marked(mark, &slow()),
            marked(mark, &fast()),
        ),
        Live::Logs { target, priority } => {
            let command = log_command(target.as_ref(), *priority, 300)?;
            // Both take their options in any order, before the name.
            let command = match command.strip_prefix("docker logs ") {
                Some(rest) => format!("docker logs -f {rest}"),
                None => command.replacen("journalctl ", "journalctl -f ", 1),
            };
            format!(
                "printf '\\n{mark} logs\\n'\n{command}\nprintf '\\n{mark} end %s\\n' $?\n"
            )
        }
    };
    // `cat` returns when ssh is gone. Then the work ends with what it started:
    // a command that hangs would otherwise stay behind.
    Ok(format!(
        "{PRELUDE}{STOP}{{\n({work}) </dev/null &\np=$!\ncat >/dev/null\nstop $p\nexit 0\n}}\n"
    ))
}

/// Lines, each cut at [`MAX_LINE`] so one without an end can't fill memory.
fn read_lines(out: ChildStdout, mut each: impl FnMut(String) -> bool) {
    let mut out = BufReader::new(out);
    let mut data = Vec::new();
    loop {
        data.clear();
        match out.by_ref().take(MAX_LINE).read_until(b'\n', &mut data) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let line = String::from_utf8_lossy(&data);
                if !each(line.trim_end_matches(['\n', '\r']).to_owned()) {
                    return;
                }
            }
        }
    }
}

/// Opens a live view. `send` gets its events and says whether anyone listens.
pub fn watch(
    watches: &Watches,
    host: &Host,
    live: &Live,
    send: impl Fn(Event) -> bool + Send + 'static,
) -> AppResult<u64> {
    let mark = new_mark();
    let text = live_script(&mark, live)?;
    let mut child = spawn(host)?;
    let mut input = child.stdin.take();
    if let Some(input) = input.as_mut() {
        // A failed connection closes this early; its message says why.
        let _ = input.write_all(text.as_bytes());
        let _ = input.flush();
    }
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let id = watches.next.fetch_add(1, Ordering::Relaxed);
    let before = watches.current.lock().replace(Watch { id, child, input });
    if let Some(before) = before {
        before.end();
    }
    if let (Some(out), Some(err)) = (out, err) {
        let watches = watches.clone();
        let logs = matches!(live, Live::Logs { .. });
        std::thread::spawn(move || serve(&watches, id, &mark, logs, out, err, send));
    }
    Ok(id)
}

fn serve(
    watches: &Watches,
    id: u64,
    mark: &str,
    logs: bool,
    out: ChildStdout,
    err: ChildStderr,
    send: impl Fn(Event) -> bool,
) {
    let problem = std::thread::spawn(move || read_capped(err, 64 * 1024));
    // A full queue makes the reader wait, and through ssh the server too.
    let (lines, receive) = mpsc::sync_channel(2000);
    std::thread::spawn(move || read_lines(out, |line| lines.send(line).is_ok()));
    let end = if logs {
        follow(&receive, mark, &send)
    } else {
        overviews(&receive, mark, &send)
    };
    drop(receive);
    // Gone already: the page stopped it, or opened another.
    let Some(watch) = watches.take(id) else {
        return;
    };
    let ended = match end {
        End::Unheard => {
            watch.end();
            return;
        }
        End::Because(error) => {
            watch.end();
            error
        }
        End::Closed { started } => {
            let mut watch = watch;
            watch.input = None;
            // ssh is on its way out; its own code tells why.
            let status = watch.child.wait().ok().and_then(|s| s.code());
            if started {
                AppError::new(
                    ErrorCode::ServerUnreachable,
                    "The connection to the server ended.",
                )
            } else {
                connection_error(&problem.join().unwrap_or_default(), status)
            }
        }
    };
    send(Event::Ended {
        code: ended.code.as_str(),
        message: ended.message,
    });
}

enum End {
    /// Nobody listens any more.
    Unheard,
    Because(AppError),
    /// The connection closed, before or after the script had started.
    Closed {
        started: bool,
    },
}

fn follow(receive: &Receiver<String>, mark: &str, send: &impl Fn(Event) -> bool) -> End {
    let (start, end) = (format!("{mark} logs"), format!("{mark} end "));
    let mut started = false;
    let mut told = false;
    let mut status: Option<String> = None;
    while status.is_none() {
        // Waits for a line, then for the rest of its batch.
        let Ok(first) = receive.recv() else {
            return End::Closed { started };
        };
        std::thread::sleep(BATCH);
        let mut batch: Vec<String> = Vec::new();
        for line in std::iter::once(first).chain(receive.try_iter().take(4 * MAX_BATCH)) {
            if line == start {
                started = true;
            } else if let Some(code) = line.strip_prefix(&end) {
                status = Some(code.to_owned());
            } else if started && !line.trim().is_empty() {
                batch.push(parse::log_line(&line));
            }
        }
        batch.drain(..batch.len().saturating_sub(MAX_BATCH));
        // One batch goes out even without lines: an empty log is open too.
        if (started && !told) || !batch.is_empty() {
            told = true;
            if !send(Event::Lines { lines: batch }) {
                return End::Unheard;
            }
        }
    }
    // The log of a container that stopped ends well; anything else said why.
    End::Because(if status.as_deref() == Some("0") {
        AppError::new(ErrorCode::NotFound, "The log ended.")
    } else {
        AppError::io("The log could not be followed.")
    })
}

fn overviews(receive: &Receiver<String>, mark: &str, send: &impl Fn(Event) -> bool) -> End {
    let tick = format!("{mark} tick");
    let mut known: HashMap<String, Section> = HashMap::new();
    let mut text = String::new();
    let mut started = false;
    loop {
        let line = match receive.recv_timeout(SILENCE) {
            Ok(line) => line,
            Err(RecvTimeoutError::Disconnected) => return End::Closed { started },
            Err(RecvTimeoutError::Timeout) => {
                return End::Because(AppError::new(
                    ErrorCode::ServerTimeout,
                    "The server took too long to answer.",
                ))
            }
        };
        started |= line.starts_with(mark);
        if line != tick {
            if text.len() + line.len() < MAX_SECTION {
                text.push_str(&line);
                text.push('\n');
            }
            continue;
        }
        // The last reading's counters are the start of this one's second.
        for (now, before) in [("cpu2", "cpu1"), ("net2", "net1"), ("uptime", "uptime1")] {
            if let Some(section) = known.remove(now) {
                known.insert(before.into(), section);
            }
        }
        known.extend(sections(mark, &text));
        text.clear();
        if known.get("system").map(|s| s.text.trim()) != Some("Linux") {
            return End::Because(AppError::new(
                ErrorCode::ServerUnsupported,
                "This page works with Linux servers.",
            ));
        }
        let overview = Box::new(parse::overview(&mut known.clone()));
        if !send(Event::Overview { overview }) {
            return End::Unheard;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(
        lines: &[&str],
        of: impl Fn(&Receiver<String>, &dyn Fn(Event) -> bool) -> End,
    ) -> (Vec<Event>, End) {
        let (send, receive) = mpsc::channel();
        for line in lines {
            send.send((*line).to_owned()).unwrap();
        }
        drop(send);
        let events = Mutex::new(Vec::new());
        let end = of(&receive, &|event| {
            events.lock().push(event);
            true
        });
        (events.into_inner(), end)
    }

    #[test]
    fn figures_come_from_two_readings() {
        let tick = |uptime: &'static str, cpu: &'static str, net: &'static str| {
            [
                "@@m uptime",
                uptime,
                "@@m =0",
                "@@m cpu2",
                cpu,
                "@@m =0",
                "@@m net2",
                net,
                "@@m =0",
                "@@m tick",
            ]
        };
        let mut lines = vec!["@@m system", "Linux", "@@m =0", "@@m host", "web", "@@m =0"];
        lines.extend(tick(
            "100.0 1",
            "cpu 100 0 100 700 100",
            "eth0: 100 0 0 0 0 0 0 0 50 0",
        ));
        lines.extend(tick(
            "102.0 1",
            "cpu 150 0 150 750 150",
            "eth0: 2100 0 0 0 0 0 0 0 250 0",
        ));
        let (events, end) = play(&lines, |r, s| overviews(r, "@@m", &s));
        assert!(matches!(end, End::Closed { started: true }));
        let [Event::Overview { overview: first }, Event::Overview { overview: second }] =
            &events[..]
        else {
            panic!("{events:?}");
        };
        assert_eq!((first.cpu, first.received), (None, None));
        assert_eq!(second.cpu, Some(50.0));
        assert_eq!((second.received, second.sent), (Some(1000), Some(100)));
        // Read once, and still known.
        assert_eq!(second.host_name, "web");
    }

    #[test]
    fn another_system_ends_the_view() {
        let (events, end) = play(&["@@m system", "Darwin", "@@m =0", "@@m tick"], |r, s| {
            overviews(r, "@@m", &s)
        });
        assert!(events.is_empty());
        assert!(matches!(end, End::Because(e) if e.code == ErrorCode::ServerUnsupported));
    }

    #[test]
    fn a_log_is_sent_in_batches_until_it_ends() {
        for (last, code) in [
            ("@@m end 0", ErrorCode::NotFound),
            ("@@m end 127", ErrorCode::Io),
        ] {
            let lines = ["Welcome!", "@@m logs", "one", "", "\u{1b}[31mtwo", last];
            let (events, end) = play(&lines, |r, s| follow(r, "@@m", &s));
            assert_eq!(
                events,
                [Event::Lines {
                    lines: vec!["one".into(), "two".into()]
                }]
            );
            assert!(matches!(end, End::Because(e) if e.code == code));
        }
    }

    #[test]
    fn live_scripts_only_read() {
        let logs = |kind, name: &str| Live::Logs {
            target: Some(Target {
                kind,
                name: name.into(),
            }),
            priority: Priority::Error,
        };
        let script = live_script("@@m", &logs(Kind::Container, "web")).unwrap();
        assert!(script.contains("\ndocker logs -f --timestamps --tail 300 'web' 2>&1"));
        let script = live_script("@@m", &logs(Kind::Service, "a.service")).unwrap();
        assert!(script
            .contains("\njournalctl -f -n 300 --no-pager -o short-iso -p err -u 'a.service' 2>&1"));
        assert!(live_script("@@m", &logs(Kind::Container, "a;b")).is_err());
        assert!(!live_script("@@m", &Live::Overview)
            .unwrap()
            .contains("sudo"));
    }

    /// The end of standard input, as when ssh goes away, stops the work.
    #[cfg(unix)]
    #[test]
    fn the_work_stops_with_the_connection() {
        let mut child = Command::new("sh")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input
            .write_all(live_script("@@m", &Live::Overview).unwrap().as_bytes())
            .unwrap();
        let (send, receive) = mpsc::channel();
        let out = child.stdout.take().unwrap();
        std::thread::spawn(move || read_lines(out, |l| send.send(l).is_ok()));
        while receive.recv_timeout(Duration::from_secs(20)).unwrap() != "@@m tick" {}
        drop(input);
        assert!(child.wait().unwrap().success());
        // Its output closes too: no part of it lives on.
        let until = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            match receive.recv_timeout(Duration::from_secs(10)) {
                Err(RecvTimeoutError::Disconnected) => break,
                other => assert!(std::time::Instant::now() < until, "{other:?}"),
            }
        }
    }
}
