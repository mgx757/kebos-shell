use super::*;

fn host(user: &str, control: bool) -> Host {
    Host {
        id: "h".into(),
        name: "web".into(),
        host: "[2001:db8::1]".into(),
        port: 2222,
        user: user.into(),
        identity_file: None,
        jump_host: Some("me@gw:22".into()),
        group_color: None,
        tmux: Some("work".into()),
        forwards: vec![crate::ssh::Forward {
            local_port: 5432,
            remote_host: "localhost".into(),
            remote_port: 5432,
        }],
        control,
    }
}

fn service(name: &str) -> Target {
    Target {
        kind: Kind::Service,
        name: name.into(),
    }
}

fn container(name: &str) -> Target {
    Target {
        kind: Kind::Container,
        name: name.into(),
    }
}

fn done(text: &str, status: i32) -> Section {
    Section {
        text: text.into(),
        status: Some(status),
    }
}

fn ready<T>(part: Part<T>) -> Vec<T> {
    match part {
        Part::Ready { items } => items,
        Part::Unavailable { reason } => panic!("unavailable: {reason}"),
    }
}

#[test]
fn ssh_never_prompts_and_opens_no_forward_or_tmux() {
    let args = arguments(&host("me", false)).unwrap();
    assert!(args.windows(2).any(|w| w == ["-o", "BatchMode=yes"]));
    assert!(args.windows(2).any(|w| w == ["-J", "me@gw:22"]));
    assert!(!args.iter().any(|a| a == "-L" || a == "-t"));
    assert_eq!(&args[args.len() - 3..], ["--", "me@2001:db8::1", "sh"]);
}

#[test]
fn only_plain_names_reach_a_command() {
    let host = host("root", true);
    for bad in [
        "",
        "-a.service",
        "a b.service",
        "a;reboot.service",
        "a'b.service",
        "$(x).service",
        "a\nb.service",
        "خدمة.service",
    ] {
        assert!(action_command(&host, &service(bad), Verb::Stop).is_err());
        assert!(log_command(Some(&service(bad)), Priority::All, 200).is_err());
    }
    for bad in ["", ".x", "-x", "a b", "a|b", "a`b`", "a/b", "a\\b"] {
        assert!(action_command(&host, &container(bad), Verb::Stop).is_err());
        assert!(log_command(Some(&container(bad)), Priority::All, 200).is_err());
    }
}

#[test]
fn sudo_never_asks_and_is_only_for_services_of_other_users() {
    let command = |user: &str, target: &Target| {
        action_command(&host(user, true), target, Verb::Restart).unwrap()
    };
    let nginx = service("nginx.service");
    assert_eq!(
        command("root", &nginx).command,
        "systemctl restart 'nginx.service'"
    );
    assert_eq!(
        command("me", &nginx).command,
        "sudo -n systemctl restart 'nginx.service'"
    );
    assert_eq!(
        command("me", &nginx).terminal,
        "sudo systemctl restart 'nginx.service'"
    );
    assert_eq!(
        command("me", &container("web-1")).command,
        "docker restart 'web-1'"
    );
}

#[test]
fn what_keeps_the_server_reachable_is_never_changed() {
    for name in [
        "ssh.service",
        "sshd.service",
        "sshd@1.service",
        "NetworkManager.service",
        "wg-quick@wg0.service",
        "openvpn-server@a.service",
        "tailscaled.service",
        "ufw.service",
    ] {
        assert!(guarded(name), "{name}");
        for verb in [Verb::Start, Verb::Stop, Verb::Restart] {
            assert!(action_command(&host("root", true), &service(name), verb).is_err());
        }
    }
    // Another kind of unit, or a name systemd would complete by itself.
    for name in ["ssh.socket", "ssh", "multi-user.target"] {
        assert!(action_command(&host("root", true), &service(name), Verb::Stop).is_err());
    }
    assert!(!guarded("nginx.service") && !guarded("sshguard.service"));
}

#[test]
fn nothing_runs_while_control_is_off() {
    let error = act(&host("root", false), &service("nginx.service"), Verb::Stop).unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionUnavailable);
}

#[test]
fn reading_uses_no_sudo() {
    let mut all: Vec<String> = detail_commands(&container("web"))
        .unwrap()
        .into_iter()
        .chain(detail_commands(&service("a.service")).unwrap())
        .map(|c| c.1)
        .collect();
    all.push(log_command(Some(&service("a.service")), Priority::Error, 9999).unwrap());
    assert!(all.iter().all(|c| !c.contains("sudo")));
    assert_eq!(
        all.last().unwrap(),
        "journalctl -n 1000 --no-pager -o short-iso -p err -u 'a.service' 2>&1"
    );
}

#[test]
fn sections_need_the_mark_of_their_own_run() {
    let text = "Welcome!\n\n@@1 a\nx\n@@2 b\n\n@@1 =0\n\n@@1 b\ncut";
    let found = sections("@@1", text);
    assert_eq!(found["a"].text.trim(), "x\n@@2 b");
    assert!(found["a"].ok());
    assert_eq!(found["b"].status, None);
}

/// The script as the server's `sh` gets it: on standard input.
#[cfg(unix)]
#[test]
fn the_script_runs_in_sh() {
    let commands = [
        ("one", "printf 'no newline'".to_owned()),
        // Would swallow the rest of the script if it could.
        ("two", "cat; false".to_owned()),
        ("three", "echo end".to_owned()),
    ];
    let mut child = Command::new("sh")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let text = script("@@m", &commands);
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let found = sections("@@m", &String::from_utf8(output.stdout).unwrap());
    assert_eq!(found["one"].text.trim(), "no newline");
    assert_eq!(found["two"].status, Some(1));
    assert_eq!(found["three"].text.trim(), "end");
}

#[cfg(target_os = "linux")]
#[test]
fn a_live_view_leaves_no_command_behind() {
    use std::os::unix::fs::PermissionsExt;
    let folder = std::env::temp_dir().join(new_mark());
    std::fs::create_dir(&folder).unwrap();
    // The first command of the overview hangs.
    let (stuck, note) = (folder.join("uname"), folder.join("pid"));
    let text = format!("#!/bin/sh\necho $$ >'{}'\nexec sleep 60\n", note.display());
    std::fs::write(&stuck, text).unwrap();
    std::fs::set_permissions(&stuck, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", folder.display(), std::env::var("PATH").unwrap());
    let mut child = Command::new("sh")
        .env("PATH", path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let script = watch::live_script("@@m", &Live::Overview).unwrap();
    input.write_all(script.as_bytes()).unwrap();
    let wait = |done: &dyn Fn() -> bool| {
        (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            done()
        })
    };
    let pid = || std::fs::read_to_string(&note).unwrap_or_default();
    assert!(wait(&|| pid().ends_with('\n')));
    let process = std::path::PathBuf::from(format!("/proc/{}/stat", pid().trim()));
    assert!(process.exists());
    drop(input);
    child.wait().unwrap();
    // Gone, or a zombie nobody has collected.
    assert!(wait(
        &|| std::fs::read_to_string(&process).map_or(true, |stat| stat.contains(") Z "))
    ));
}

#[test]
fn a_failed_connection_says_what_to_do() {
    let code = |text: &str, status| connection_error(text, Some(status)).code;
    assert_eq!(
        code("me@h: Permission denied (publickey,password).\r\n", 255),
        ErrorCode::SshKeyNeeded
    );
    assert_eq!(
        code(
            "No ED25519 host key is known for h.\r\nHost key verification failed.\r\n",
            255
        ),
        ErrorCode::SshHostKey
    );
    assert_eq!(
        code("ssh: connect to host h port 22: Connection timed out", 255),
        ErrorCode::ServerUnreachable
    );
    assert_eq!(
        code(
            "'sh' is not recognized as an internal or external command",
            1
        ),
        ErrorCode::ServerUnsupported
    );
}

#[test]
fn an_overview_is_read() {
    let mut found: HashMap<String, Section> = [
        ("host", "web-1"),
        ("os", "Ubuntu 24.04.3 LTS"),
        ("uptime", "93784.52 180000.00"),
        ("uptime1", "93783.52 180000.00"),
        ("load", "0.42 0.30 0.25 1/312 4242"),
        ("cores", "2"),
        ("memory", "MemTotal: 2000 kB\nMemAvailable: 500 kB\nSwapTotal: 0 kB\nSwapFree: 0 kB"),
        ("cpu1", "cpu  100 0 100 700 100 0 0 0 0 0"),
        ("cpu2", "cpu  150 0 150 750 150 0 0 0 0 0"),
        ("net1", "Inter-|\n face |bytes\n lo: 9 0 0 0 0 0 0 0 9 0\n eth0:100 0 0 0 0 0 0 0 50 0"),
        ("net2", "    lo: 99 0 0 0 0 0 0 0 99 0\n  eth0: 1100 0 0 0 0 0 0 0 250 0"),
        ("disks", "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/vda1 1000 450 450 50% /\ntmpfs 10 0 10 0% /run\n/dev/loop0 5 5 0 100% /snap/core/1\n/dev/vdb 100 98 2 98% /mnt/my data\n/dev/vda1 1000 450 450 50% /"),
        ("logins", "me pts/0 10.0.0.2 Mon Dec 28 10:00 still logged in\n\nwtmp begins Mon"),
        ("services", "a.service loaded failed failed A\nb.service loaded active running B\n"),
        ("containers", "1|web|nginx|running|Up 2 days (unhealthy)|\n2|job|x|exited|Exited (1) 2 days ago|\n"),
        ("reboot", ""),
    ]
    .into_iter()
    .map(|(name, text)| (name.to_owned(), done(text, 0)))
    .collect();
    let o = parse::overview(&mut found);
    assert_eq!(
        (o.host_name.as_str(), o.uptime_seconds),
        ("web-1", Some(93784))
    );
    assert_eq!(o.memory_used, Some(1500 * 1024));
    assert_eq!(o.cpu, Some(50.0));
    assert_eq!((o.received, o.sent), (Some(1000), Some(200)));
    let mounts: Vec<_> = o
        .disks
        .iter()
        .map(|d| (d.mount.as_str(), d.percent))
        .collect();
    assert_eq!(mounts, [("/", 50.0), ("/mnt/my data", 98.0)]);
    assert_eq!(o.logins.len(), 1);
    assert_eq!(o.failed_services, Some(vec!["a.service".into()]));
    assert_eq!(o.running_services, Some(1));
    let containers = o.containers.unwrap();
    assert_eq!((containers.running, containers.total), (1, 2));
    assert_eq!(containers.troubled, ["web"]);
    assert!(o.reboot_needed);
    // A server that answers nothing gives no made-up numbers.
    let empty = parse::overview(&mut HashMap::new());
    assert_eq!(empty, Overview::default());
}

#[test]
fn an_action_without_an_answer_may_have_run() {
    let code = |text: &str| unanswered(connection_error(text, Some(255))).code;
    assert_eq!(
        code("client_loop: send disconnect: Connection reset"),
        ErrorCode::ServerTimeout
    );
    for never in [
        "ssh: connect to host h port 22: Connection refused",
        "ssh: Could not resolve hostname h: Name or service not known",
    ] {
        assert_eq!(code(never), ErrorCode::ServerUnreachable);
    }
    assert_eq!(code("Permission denied"), ErrorCode::SshKeyNeeded);
}

#[test]
fn services_list_failed_ones_first() {
    let text = "cron.service loaded active running Regular background program processing daemon\nssh.service loaded active running OpenBSD Secure Shell server\n● app.service loaded failed failed My app\nplymouth.service not-found inactive dead plymouth.service\nold.service loaded inactive dead Old\n  _worker.service loaded active running Separate worker\n";
    let items = ready(parse::services(&done(text, 0)));
    let names: Vec<_> = items.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "app.service",
            "_worker.service",
            "cron.service",
            "ssh.service",
            "old.service"
        ]
    );
    assert_eq!(items[0].description, "My app");
    assert!(items[3].guarded && !items[2].guarded);
    assert_eq!(
        parse::services(&done(
            "\nSystem has not been booted with systemd as init system (PID 1). Can't operate.\n",
            1
        )),
        Part::Unavailable {
            reason:
                "System has not been booted with systemd as init system (PID 1). Can't operate."
                    .into()
        }
    );
}

#[test]
fn containers_ports_and_processes_are_read() {
    let items = ready(parse::containers(&done(
        "WARNING: something\na1|old|redis:7|exited|Exited (0) 2 days ago|\nb2|web|nginx|running|Up 3 hours|0.0.0.0:80->80/tcp\n",
        0,
    )));
    assert_eq!(items[0].name, "web");
    assert_eq!(items.len(), 2);
    let ports = ready(parse::ports(&done(
        "LISTEN 0 511 0.0.0.0:80 0.0.0.0:* users:((\"nginx\",pid=812,fd=6))\nLISTEN 0 511 [::]:80 [::]:*\nLISTEN 0 244 127.0.0.1:5432 0.0.0.0:*\nLISTEN 0 4096 127.0.0.53%lo:53 0.0.0.0:*\ntcp 0 0 *:8080 *:* LISTEN\n",
        0,
    )));
    let shown: Vec<_> = ports.iter().map(|p| (p.port, p.open)).collect();
    assert_eq!(
        shown,
        [(53, false), (80, true), (5432, false), (8080, true)]
    );
    assert_eq!(ports[1].process.as_deref(), Some("nginx"));
    assert_eq!(ports[1].addresses, ["0.0.0.0", "::"]);
    let rows = ready(parse::processes(&done(
        "  812 www-data 12.5 1.2 01:02:03 nginx\n    1 root 0.0 0.1 5-01:00:00 my app\n",
        0,
    )));
    assert_eq!((rows[0].pid, rows[0].cpu), (812, 12.5));
    assert_eq!(rows[1].command, "my app");
}

#[test]
fn logs_lose_their_escape_sequences() {
    let lines = ready(parse::logs(&done(
        "a \u{1b}[31mred\u{1b}[0m\u{7}\n\nb\tc\r\n",
        0,
    )));
    assert_eq!(lines, ["a red", "b    c"]);
}

#[test]
fn a_password_for_sudo_sends_the_user_to_a_terminal() {
    for text in [
        "sudo: a password is required",
        "sudo: interactive authentication is required",
        "sh: 1: sudo: not found",
    ] {
        assert!(action_result(&done(text, 1)).needs_terminal, "{text}");
    }
    let failed = action_result(&done("Job for a.service failed.\n", 1));
    assert!(!failed.ok && !failed.needs_terminal);
    assert_eq!(failed.output, "Job for a.service failed.");
    assert!(action_result(&done("", 0)).ok);
}

/// Against a real server: `OLUZA_SHELL_LIVE_SSH=user@host:port:keyfile`.
#[test]
#[ignore = "needs a server"]
fn live() {
    let spec = std::env::var("OLUZA_SHELL_LIVE_SSH").unwrap();
    let (user, rest) = spec.split_once('@').unwrap();
    let mut parts = rest.splitn(3, ':');
    let mut live = host(user, true);
    live.host = parts.next().unwrap().into();
    live.port = parts.next().unwrap().parse().unwrap();
    live.identity_file = parts.next().map(Into::into);
    live.jump_host = None;
    let watches = Watches::default();
    let (send, receive) = mpsc::channel();
    let id = watch(&watches, &live, &Live::Overview, move |e| {
        send.send(e).is_ok()
    })
    .unwrap();
    for _ in 0..3 {
        println!(
            "{:?}",
            receive.recv_timeout(Duration::from_secs(15)).unwrap()
        );
    }
    watches.stop(id);
    println!("{:#?}", services(&live));
    println!("{:#?}", containers(&live));
    println!("{:#?}", activity(&live));
    if let Ok(name) = std::env::var("OLUZA_SHELL_LIVE_SERVICE") {
        for verb in [Verb::Stop, Verb::Start, Verb::Restart] {
            println!("{verb:?} {:?}", act(&live, &service(&name), verb));
        }
        println!("{:#?}", detail(&live, &service(&name)));
    }
    if let Ok(name) = std::env::var("OLUZA_SHELL_LIVE_CONTAINER") {
        for verb in [Verb::Stop, Verb::Start] {
            println!("{verb:?} {:?}", act(&live, &container(&name), verb));
        }
        println!("{:#?}", detail(&live, &container(&name)));
        let view = Live::Logs {
            target: Some(container(&name)),
            priority: Priority::All,
        };
        let (send, receive) = mpsc::channel();
        let id = watch(&watches, &live, &view, move |e| send.send(e).is_ok()).unwrap();
        for _ in 0..3 {
            println!("follow {:?}", receive.recv_timeout(Duration::from_secs(9)));
        }
        // Stopped elsewhere: the view ends by itself.
        act(&live, &container(&name), Verb::Stop).unwrap();
        println!("follow {:?}", receive.recv_timeout(Duration::from_secs(9)));
        println!("follow {:?}", receive.recv_timeout(Duration::from_secs(9)));
        act(&live, &container(&name), Verb::Start).unwrap();
        watches.stop(id);
    }
}

#[test]
fn details_are_read_without_secrets() {
    let shown = |part| -> Vec<(&str, String)> {
        ready(part)
            .into_iter()
            .map(|f: Fact| (f.key, f.value))
            .collect()
    };
    let text = "ActiveState=active\nSubState=running\nResult=success\nActiveEnterTimestamp=Tue 2026-12-29 11:44:34 UTC\nMainPID=812\nMemoryCurrent=18446744073709551615\nTasksCurrent=[not set]\nNRestarts=0\nUnitFileState=enabled\nFragmentPath=/x\n";
    let facts = shown(parse::service_facts(&done(text, 0)));
    let keys: Vec<_> = facts.iter().map(|f| f.0).collect();
    assert_eq!(keys, ["state", "since", "pid", "restarts", "boot", "file"]);
    assert_eq!(facts[0].1, "active (running)");
    let line = "running|healthy|0|2026-12-26T10:00:00Z|2026-12-01T10:00:00Z|2|always|nginx:1|front back |/data |";
    let facts = shown(parse::container_facts(
        &done(line, 0),
        &done("0.5%|12MiB / 1GiB|1kB / 2kB\n", 0),
    ));
    assert!(facts.contains(&("cpu", "0.5%".into())));
    assert!(facts.contains(&("networks", "front back".into())));
    assert!(!facts.iter().any(|f| f.0 == "exitCode"));
    assert!(!parse::INSPECT.contains("Env"));
}
