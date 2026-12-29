//! Turns what the server's commands printed into values. Pure functions.
use super::*;

/// Processes shown, busiest first.
const MAX_PROCESSES: usize = 25;
const MAX_LOG_LINE: usize = 2000;

fn count<T>(items: impl Iterator<Item = T>) -> Option<u32> {
    u32::try_from(items.count()).ok()
}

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
    let clock = |text: String| -> Option<f64> { text.split_whitespace().next()?.parse().ok() };
    let uptime = clock(text("uptime"));
    let seconds = uptime
        .zip(clock(text("uptime1")))
        .map(|(now, before)| now - before)
        .filter(|s| *s > 0.0);
    let traffic = network(&text("net1"))
        .zip(network(&text("net2")))
        .zip(seconds);
    let rate =
        |now: u64, before: u64, seconds: f64| (now.saturating_sub(before) as f64 / seconds) as u64;
    let load: Vec<f64> = text("load")
        .split_whitespace()
        .take(3)
        .filter_map(|f| f.parse().ok())
        .collect();
    let mut result = Overview {
        host_name: line(text("host")),
        os: line(text("os")),
        kernel: line(text("kernel")),
        uptime_seconds: uptime.map(|s| s as u64),
        load: if load.len() == 3 { load } else { Vec::new() },
        cores: text("cores").trim().parse().ok(),
        cpu,
        memory_total: memory.get("MemTotal").copied(),
        memory_used: used("MemTotal", "MemAvailable"),
        swap_total: memory.get("SwapTotal").copied(),
        swap_used: used("SwapTotal", "SwapFree"),
        received: traffic.map(|((a, b), s)| rate(b.0, a.0, s)),
        sent: traffic.map(|((a, b), s)| rate(b.1, a.1, s)),
        disks: disks(&text("disks")),
        logins: text("logins")
            .lines()
            .map(|l| clean(l.trim()))
            .filter(|l| !l.is_empty() && !l.contains("tmp begins"))
            .take(5)
            .collect(),
        ..Overview::default()
    };
    if let Part::Ready { items } = services(&section(found, "services")) {
        let failed = items.iter().filter(|s| s.active == "failed");
        result.failed_services = Some(failed.map(|s| s.name.clone()).collect());
        result.running_services = count(items.iter().filter(|s| s.sub == "running"));
    }
    if let Part::Ready { items } = containers(&section(found, "containers")) {
        let troubled = |c: &&Container| {
            matches!(c.state.as_str(), "restarting" | "dead") || c.status.contains("(unhealthy)")
        };
        result.containers = Some(ContainerCounts {
            running: count(items.iter().filter(|c| c.state == "running")).unwrap_or(0),
            total: count(items.iter()).unwrap_or(0),
            troubled: items
                .iter()
                .filter(troubled)
                .map(|c| c.name.clone())
                .collect(),
        });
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
            let line = line.trim_start_matches(|c: char| {
                c.is_whitespace() || matches!(c, '●' | '○' | '×' | '*')
            });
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

pub fn log_line(line: &str) -> String {
    clean(line).chars().take(MAX_LOG_LINE).collect()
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
            .map(log_line)
            .filter(|l| !l.trim().is_empty())
            .collect(),
    }
}

/// What `systemctl show` is asked for, in the order it is shown.
pub const SHOWN: [&str; 11] = [
    "ActiveState",
    "SubState",
    "Result",
    "ActiveEnterTimestamp",
    "InactiveEnterTimestamp",
    "MainPID",
    "MemoryCurrent",
    "TasksCurrent",
    "NRestarts",
    "UnitFileState",
    "FragmentPath",
];

pub fn service_facts(section: &Section) -> Part<Fact> {
    if !section.ok() {
        return unavailable(section);
    }
    let values: HashMap<&str, &str> = section
        .text
        .lines()
        .filter_map(|l| l.split_once('='))
        .collect();
    let get = |key: &str| values.get(key).map_or("", |v| v.trim());
    let active = get("ActiveState") == "active";
    // A number systemd doesn't have is "[not set]" or the largest one.
    let number = |key: &str| {
        let value = get(key);
        value
            .parse::<u64>()
            .ok()
            .filter(|n| *n < u64::MAX)
            .map(|_| value)
    };
    let state = format!("{} ({})", get("ActiveState"), get("SubState"));
    let since = if active {
        get("ActiveEnterTimestamp")
    } else {
        get("InactiveEnterTimestamp")
    };
    facts([
        ("state", &state),
        (
            "result",
            Some(get("Result"))
                .filter(|r| *r != "success")
                .unwrap_or(""),
        ),
        ("since", since),
        ("pid", number("MainPID").filter(|n| *n != "0").unwrap_or("")),
        ("memory", number("MemoryCurrent").unwrap_or("")),
        ("tasks", number("TasksCurrent").unwrap_or("")),
        ("restarts", number("NRestarts").unwrap_or("")),
        ("boot", get("UnitFileState")),
        ("file", get("FragmentPath")),
    ])
}

/// Never `.Config.Env`: a container's variables hold its secrets.
pub const INSPECT: &str = "{{.State.Status}}|{{if .State.Health}}{{.State.Health.Status}}{{end}}|{{.State.ExitCode}}|{{.State.StartedAt}}|{{.Created}}|{{.RestartCount}}|{{.HostConfig.RestartPolicy.Name}}|{{.Config.Image}}|{{range $name, $net := .NetworkSettings.Networks}}{{$name}} {{end}}|{{range .Mounts}}{{.Destination}} {{end}}";

pub fn container_facts(section: &Section, stats: &Section) -> Part<Fact> {
    let line = section.text.lines().find(|l| l.matches('|').count() >= 9);
    let (true, Some(line)) = (section.ok(), line) else {
        return unavailable(section);
    };
    let f: Vec<&str> = line.split('|').map(str::trim).collect();
    let live: Vec<&str> = stats.text.trim().split('|').map(str::trim).collect();
    let live = |i: usize| live.get(i).copied().unwrap_or("");
    let running = f[0] == "running";
    facts([
        ("state", f[0]),
        ("health", f[1]),
        (
            "exitCode",
            if running || f[0] == "created" {
                ""
            } else {
                f[2]
            },
        ),
        ("since", if running { f[3] } else { "" }),
        ("cpu", if running { live(0) } else { "" }),
        ("memoryUse", if running { live(1) } else { "" }),
        ("traffic", if running { live(2) } else { "" }),
        ("restarts", f[5]),
        ("restartPolicy", f[6]),
        ("image", f[7]),
        ("networks", f[8]),
        ("mounts", f[9]),
        ("created", f[4]),
    ])
}

fn facts<const N: usize>(all: [(&'static str, &str); N]) -> Part<Fact> {
    Part::Ready {
        items: all
            .into_iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(key, value)| Fact {
                key,
                value: clean(value).chars().take(500).collect(),
            })
            .collect(),
    }
}
