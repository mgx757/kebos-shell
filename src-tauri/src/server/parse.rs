//! Turns what the server's commands printed into values. Pure functions.
use super::*;

/// Processes shown, busiest first.
const MAX_PROCESSES: usize = 25;
const MAX_LOG_LINE: usize = 2000;

fn unavailable<T>(section: &Section) -> Part<T> {
    Part::Unavailable {
        reason: section.reason(),
    }
}

/// `Key:   123 kB` lines, in bytes.
fn memory(text: &str) -> HashMap<&str, u64> {
    text.lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            let kb: u64 = value.split_whitespace().next()?.parse().ok()?;
            Some((key, kb * 1024))
        })
        .collect()
}

/// The first line of `/proc/stat`: everything counted, and the idle part
/// (idle and waiting for a disk).
fn cpu_times(text: &str) -> Option<(f64, f64)> {
    let fields: Vec<f64> = text
        .split_whitespace()
        .skip(1)
        .filter_map(|f| f.parse().ok())
        .collect();
    (fields.len() >= 5).then(|| (fields.iter().take(8).sum(), fields[3] + fields[4]))
}

/// Bytes received and sent on every interface but loopback.
fn network(text: &str) -> Option<(u64, u64)> {
    let mut total = None;
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let fields: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|f| f.parse().ok())
            .collect();
        if name.trim() == "lo" || fields.len() < 9 {
            continue;
        }
        let (received, sent) = total.unwrap_or((0u64, 0u64));
        total = Some((
            received.saturating_add(fields[0]),
            sent.saturating_add(fields[8]),
        ));
    }
    total
}

/// `df -P -k`, without file systems that are no disk. The root is always kept:
/// inside a container it is an overlay, and still the disk to watch.
fn disks(text: &str) -> Vec<Disk> {
    const VIRTUAL: [&str; 9] = [
        "tmpfs", "devtmpfs", "udev", "overlay", "shm", "none", "efivarfs", "squashfs", "dev",
    ];
    let mut seen = HashSet::new();
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let (device, mount) = (*fields.first()?, fields.get(5..)?.join(" "));
            let kb = |i: usize| fields.get(i)?.parse::<u64>().ok();
            let (total, used, free) = (kb(1)?, kb(2)?, kb(3)?);
            let hidden = VIRTUAL.contains(&device)
                || ["/snap/", "/run/", "/sys/", "/proc/", "/dev/", "/etc/"]
                    .iter()
                    .any(|p| mount.starts_with(p));
            if total == 0 || mount.is_empty() || (hidden && mount != "/") {
                return None;
            }
            let basis = used + free;
            // One disk mounted in several places counts once, the first time.
            let key = if device.starts_with("/dev/") {
                device
            } else {
                mount.as_str()
            };
            seen.insert(key.to_owned()).then(|| Disk {
                device: clean(device),
                mount: clean(&mount),
                total: total * 1024,
                used: used * 1024,
                percent: if basis > 0 {
                    used as f64 / basis as f64 * 100.0
                } else {
                    0.0
                },
            })
        })
        .collect()
}

pub fn overview(found: &mut HashMap<String, Section>) -> Overview {
    let mut text = |name: &str| section(found, name).text;
    let line = |text: String| clean(text.trim());
    let memory_text = text("memory");
    let memory = memory(&memory_text);
    let used =
        |total: &str, free: &str| Some(memory.get(total)?.saturating_sub(*memory.get(free)?));
    let cpu = cpu_times(&text("cpu1"))
        .zip(cpu_times(&text("cpu2")))
        .and_then(|((total1, idle1), (total2, idle2))| {
            let total = total2 - total1;
            (total > 0.0).then(|| ((1.0 - (idle2 - idle1) / total) * 100.0).clamp(0.0, 100.0))
        });
    let traffic = network(&text("net1")).zip(network(&text("net2")));
    let load: Vec<f64> = text("load")
        .split_whitespace()
        .take(3)
        .filter_map(|f| f.parse().ok())
        .collect();
    let mut result = Overview {
        host_name: line(text("host")),
        os: line(text("os")),
        kernel: line(text("kernel")),
        uptime_seconds: text("uptime")
            .split_whitespace()
            .next()
            .and_then(|f| f.parse::<f64>().ok())
            .map(|s| s as u64),
        load: if load.len() == 3 { load } else { Vec::new() },
        cores: text("cores").trim().parse().ok(),
        cpu,
        memory_total: memory.get("MemTotal").copied(),
        memory_used: used("MemTotal", "MemAvailable"),
        swap_total: memory.get("SwapTotal").copied(),
        swap_used: used("SwapTotal", "SwapFree"),
        received: traffic.map(|(a, b)| b.0.saturating_sub(a.0)),
        sent: traffic.map(|(a, b)| b.1.saturating_sub(a.1)),
        disks: disks(&text("disks")),
        logins: text("logins")
            .lines()
            .map(|l| clean(l.trim()))
            .filter(|l| !l.is_empty() && !l.contains("tmp begins"))
            .take(5)
            .collect(),
        ..Overview::default()
    };
    let failed = section(found, "failed");
    if failed.ok() {
        let count = failed.text.lines().filter(|l| !l.trim().is_empty()).count();
        result.failed_services = u32::try_from(count).ok();
    }
    result.reboot_needed = section(found, "reboot").ok();
    result
}

/// Failed first, then running, then the rest, each by name.
pub fn services(section: &Section) -> Part<Service> {
    if !section.ok() {
        return unavailable(section);
    }
    let mut items: Vec<Service> = section
        .text
        .lines()
        .filter_map(|line| {
            // Some versions mark a failed unit even with --plain.
            let line = line.trim_start_matches(|c: char| !c.is_ascii_alphanumeric());
            let mut rest = line;
            let mut fields = [""; 4];
            for field in &mut fields {
                rest = rest.trim_start();
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                *field = &rest[..end];
                rest = &rest[end..];
            }
            let [name, load, active, sub] = fields;
            // "not-found" is a unit others mention and nobody installed.
            (name.ends_with(".service") && !sub.is_empty() && load != "not-found").then(|| {
                Service {
                    name: clean(name),
                    active: clean(active),
                    sub: clean(sub),
                    description: clean(rest.trim()),
                    guarded: guarded(name) || !valid_unit(name),
                }
            })
        })
        .collect();
    let rank = |s: &Service| match (s.active.as_str(), s.sub.as_str()) {
        ("failed", _) => 0,
        (_, "running") => 1,
        _ => 2,
    };
    items.sort_by(|a, b| rank(a).cmp(&rank(b)).then_with(|| a.name.cmp(&b.name)));
    Part::Ready { items }
}

pub fn containers(section: &Section) -> Part<Container> {
    if !section.ok() {
        return unavailable(section);
    }
    let mut items: Vec<Container> = section
        .text
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(6, '|').map(clean);
            let mut next = || fields.next();
            Some(Container {
                id: next()?,
                name: next()?,
                image: next()?,
                state: next()?,
                status: next()?,
                ports: next()?,
            })
        })
        .collect();
    items.sort_by(|a, b| (a.state != "running", &a.name).cmp(&(b.state != "running", &b.name)));
    Part::Ready { items }
}

pub fn processes(section: &Section) -> Part<Process> {
    let items: Vec<Process> = section
        .text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some(Process {
                pid: fields.next()?.parse().ok()?,
                user: clean(fields.next()?),
                cpu: fields.next()?.parse().ok()?,
                memory: fields.next()?.parse().ok()?,
                elapsed: clean(fields.next()?),
                command: clean(&fields.collect::<Vec<_>>().join(" ")),
            })
        })
        .take(MAX_PROCESSES)
        .collect();
    if items.is_empty() {
        unavailable(section)
    } else {
        Part::Ready { items }
    }
}

/// `ss -tln`, with or without `-p`, or the table of `netstat -tln`.
pub fn ports(section: &Section) -> Part<Port> {
    if !section.ok() {
        return unavailable(section);
    }
    let mut ports: BTreeMap<u16, Port> = BTreeMap::new();
    for line in section.text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let listens = fields.first() == Some(&"LISTEN") || fields.get(5) == Some(&"LISTEN");
        let Some((address, number)) = fields
            .get(3)
            .filter(|_| listens)
            .and_then(|local| local.rsplit_once(':'))
        else {
            continue;
        };
        let Ok(number) = number.parse::<u16>() else {
            continue;
        };
        let address = clean(address.trim_start_matches('[').trim_end_matches(']'));
        // users:(("nginx",pid=812,fd=6))
        let process = line
            .split_once("((\"")
            .and_then(|(_, rest)| rest.split_once('"'))
            .map(|(name, _)| clean(name));
        let port = ports.entry(number).or_insert_with(|| Port {
            port: number,
            addresses: Vec::new(),
            process: None,
            open: false,
        });
        port.open |= !(address.starts_with("127.")
            || address == "::1"
            || address.starts_with("::ffff:127."));
        if !port.addresses.contains(&address) {
            port.addresses.push(address);
        }
        port.process = port.process.take().or(process);
    }
    Part::Ready {
        items: ports.into_values().collect(),
    }
}

/// Oldest first, as printed. A log cut off by the size limit is still shown.
pub fn logs(section: &Section) -> Part<String> {
    if section.status.is_some_and(|s| s != 0) {
        return unavailable(section);
    }
    Part::Ready {
        items: section
            .text
            .lines()
            .map(|l| clean(l).chars().take(MAX_LOG_LINE).collect::<String>())
            .filter(|l| !l.trim().is_empty())
            .collect(),
    }
}
