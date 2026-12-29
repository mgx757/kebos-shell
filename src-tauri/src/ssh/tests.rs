use super::*;
use crate::error::ErrorCode;
use crate::proptest_support::config;
use proptest::prelude::*;

fn host() -> Host {
    Host {
        id: uuid::Uuid::new_v4().to_string(),
        name: "Build box".into(),
        host: "build.example.com".into(),
        port: 2222,
        user: "deploy".into(),
        identity_file: None,
        jump_host: None,
        group_color: Some(2),
        tmux: None,
        forwards: Vec::new(),
        control: false,
    }
}

fn input(host: &Host) -> HostInput {
    HostInput {
        name: host.name.clone(),
        host: host.host.clone(),
        port: host.port,
        user: host.user.clone(),
        identity_file: host.identity_file.clone(),
        jump_host: host.jump_host.clone(),
        group_color: host.group_color,
        tmux: host.tmux.clone(),
        forwards: host.forwards.clone(),
    }
}

/// A file that exists, for identity files.
fn existing_file() -> String {
    std::env::current_exe()
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

#[test]
fn arguments_are_a_list_with_the_target_last() {
    let mut h = host();
    h.identity_file = Some(existing_file());
    h.jump_host = Some("jump@bastion.example.com:2200".into());
    let args = arguments(&h).unwrap();
    assert_eq!(
        args,
        vec![
            "-p".to_string(),
            "2222".into(),
            "-o".into(),
            "ServerAliveInterval=15".into(),
            "-o".into(),
            "ServerAliveCountMax=3".into(),
            "-i".into(),
            existing_file(),
            "-J".into(),
            "jump@bastion.example.com:2200".into(),
            "--".into(),
            "deploy@build.example.com".into(),
        ]
    );
}

#[test]
fn an_ipv6_address_loses_its_brackets_in_the_target_only() {
    let mut h = host();
    h.host = "[2001:db8::1]".into();
    h.jump_host = Some("u@[::1]:22".into());
    let args = arguments(&h).unwrap();
    assert_eq!(args.last().unwrap(), "deploy@2001:db8::1");
    assert!(args.contains(&"u@[::1]:22".to_string()));
}

#[test]
fn values_that_could_be_options_or_are_malformed_are_refused() {
    let bad_hosts = [
        "",
        "-oProxyCommand=x",
        "a b",
        "a;b",
        "a@b",
        "[::1",
        "[nope]",
        "a\"b",
        "host\n",
    ];
    for bad in bad_hosts {
        let mut h = host();
        h.host = bad.into();
        assert!(arguments(&h).is_err(), "host {bad:?}");
    }
    for bad in ["", "-x", "a b", "a@b", "a/b", "ü", "a\0"] {
        let mut h = host();
        h.user = bad.into();
        assert!(arguments(&h).is_err(), "user {bad:?}");
    }
    let mut h = host();
    h.port = 0;
    assert!(arguments(&h).is_err());
    let bad_jumps = [
        "-oProxyCommand=x",
        "u@-h",
        "-u@h",
        "u@h:0",
        "u@h:70000",
        "u@h:x",
        "a,b",
        "u@h p",
    ];
    for bad in bad_jumps {
        let mut h = host();
        h.jump_host = Some(bad.into());
        assert!(arguments(&h).is_err(), "jump {bad:?}");
    }
    for bad in ["relative.key", "-i", r"C:\no\such\file", ""] {
        let mut h = host();
        h.identity_file = Some(bad.into());
        assert!(arguments(&h).is_err(), "identity {bad:?}");
    }
    let mut h = host();
    h.group_color = Some(6);
    assert!(arguments(&h).is_err());
}

proptest! {
    #![proptest_config(config())]

    /// Whatever the fields hold, an accepted host yields only the fixed options (the keep-alive `-o` pair among them),
    /// each followed by a value that isn't an option, then `--` and the target.
    #[test]
    fn no_input_can_add_an_option(
        name in "\\PC{0,12}",
        host_part in "\\PC{0,24}",
        user in "\\PC{0,12}",
        jump in proptest::option::of("\\PC{0,30}"),
        port in any::<u16>(),
        with_identity in any::<bool>(),
    ) {
        let h = Host {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            host: host_part,
            port,
            user,
            identity_file: with_identity.then(existing_file),
            jump_host: jump,
            group_color: None,
            tmux: None,
            forwards: Vec::new(),
            control: false,
        };
        if let Ok(args) = arguments(&h) {
            let n = args.len();
            prop_assert!(args[n - 2] == "--");
            prop_assert!(!args[n - 1].starts_with('-'));
            let mut i = 0;
            while i < n - 2 {
                prop_assert!(matches!(args[i].as_str(), "-p" | "-i" | "-J" | "-o"));
                prop_assert!(!args[i + 1].starts_with('-'));
                // `-o` is only ever one of the fixed keep-alive settings.
                if args[i] == "-o" {
                    prop_assert!(matches!(
                        args[i + 1].as_str(),
                        "ServerAliveInterval=15" | "ServerAliveCountMax=3"
                    ));
                }
                i += 2;
            }
            prop_assert!(!args.iter().any(|a| a.contains('\0') || a.contains('\n')));
        }
    }

    /// Hosts built from valid parts are accepted, so the property above is not
    /// passing only because everything is refused.
    #[test]
    fn valid_hosts_are_accepted(
        label in "[a-z][a-z0-9-]{0,20}",
        user in "[A-Za-z0-9_][A-Za-z0-9._-]{0,15}",
        port in 1u16..,
    ) {
        let mut h = host();
        h.host = format!("{label}.example.com");
        h.user = user;
        h.port = port;
        prop_assert!(arguments(&h).is_ok());
    }
}

#[test]
fn find_ssh_uses_the_override_in_debug_builds() {
    std::env::set_var("OLUZA_SHELL_SSH_PATH", existing_file());
    assert_eq!(find_ssh().unwrap(), PathBuf::from(existing_file()));
    std::env::remove_var("OLUZA_SHELL_SSH_PATH");
}

// ---- hosts.json -------------------------------------------------------------

fn temp_path(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("oluza-ssh-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn hosts_are_saved_listed_updated_and_removed() {
    let path = temp_path("hosts.json");
    let mut store = HostStore::open(path.clone());
    let mut padded = input(&host());
    padded.name = "  Build box  ".into();
    let hosts = store.add(padded).unwrap();
    assert_eq!(hosts.len(), 1);
    assert_eq!(hosts[0].name, "Build box");
    assert_eq!(HostStore::open(path.clone()).list(), hosts);
    let mut edited = hosts[0].clone();
    edited.port = 22;
    assert_eq!(store.update(edited).unwrap()[0].port, 22);
    let mut invalid = input(&host());
    invalid.user = "-x".into();
    assert_eq!(
        store.add(invalid).unwrap_err().code,
        ErrorCode::InvalidInput
    );
    assert!(store.remove(&hosts[0].id).unwrap().is_empty());
    assert_eq!(
        store.remove(&hosts[0].id).unwrap_err().code,
        ErrorCode::NotFound
    );
}

#[test]
fn a_version_1_file_loads() {
    let path = temp_path("hosts.json");
    let id = uuid::Uuid::new_v4();
    fs::write(
        &path,
        format!(
            r#"{{"schemaVersion":1,"hosts":[{{"id":"{id}","name":"A","host":"a.example.com","port":22,"user":"me"}}]}}"#
        ),
    )
    .unwrap();
    let mut store = HostStore::open(path.clone());
    assert_eq!(store.list().len(), 1);
    assert_eq!(store.list()[0].identity_file, None);
    // Version 2: no tmux and no forwards, and saved as the newest version.
    assert_eq!(store.list()[0].tmux, None);
    assert!(store.list()[0].forwards.is_empty());
    let mut changed = store.list()[0].clone();
    changed.tmux = Some("work".into());
    store.update(changed).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("\"schemaVersion\": 3"), "{saved}");
    assert_eq!(
        HostStore::open(path).list()[0].tmux.as_deref(),
        Some("work")
    );
}

#[test]
fn tmux_opens_or_joins_a_session_after_the_target() {
    let mut h = host();
    h.tmux = Some("main".into());
    let args = arguments(&h).unwrap();
    let n = args.len();
    assert_eq!(args[n - 3], "--");
    assert_eq!(args[n - 2], "deploy@build.example.com");
    assert_eq!(
        args[n - 1],
        "command -v tmux >/dev/null 2>&1 && exec tmux new-session -A -s main || exec \"$SHELL\" -l"
    );
    assert!(args.contains(&"-t".to_string()));
    for bad in ["", "a b", "a;b", "$(x)", "-x", &"x".repeat(33)] {
        h.tmux = Some(bad.into());
        if bad.is_empty() {
            continue;
        }
        assert!(arguments(&h).is_err(), "tmux {bad:?}");
    }
}

#[test]
fn forwards_listen_on_this_computer_only() {
    let mut h = host();
    h.forwards = vec![
        Forward {
            local_port: 5432,
            remote_host: "localhost".into(),
            remote_port: 5432,
        },
        Forward {
            local_port: 8080,
            remote_host: "[::1]".into(),
            remote_port: 80,
        },
    ];
    let args = arguments(&h).unwrap();
    assert!(args
        .windows(2)
        .any(|w| w == ["-L", "127.0.0.1:5432:localhost:5432"]));
    assert!(args
        .windows(2)
        .any(|w| w == ["-L", "127.0.0.1:8080:[::1]:80"]));
    let bad = |forwards: Vec<Forward>| {
        let mut h = host();
        h.forwards = forwards;
        arguments(&h).is_err()
    };
    let f = |l: u16, host: &str, r: u16| Forward {
        local_port: l,
        remote_host: host.into(),
        remote_port: r,
    };
    assert!(bad(vec![f(0, "localhost", 1)]));
    assert!(bad(vec![f(1, "localhost", 0)]));
    assert!(bad(vec![f(1, "-oProxyCommand=x", 2)]));
    assert!(bad(vec![f(1, "a b", 2)]));
    assert!(bad(vec![f(1, "a", 2), f(1, "b", 3)]));
    assert!(bad((1..=11).map(|p| f(p, "a", 1)).collect()));
}

#[test]
fn a_newer_or_damaged_file_is_preserved_and_never_written() {
    let contents = [
        r#"{"schemaVersion":4,"hosts":[]}"#,
        "not json",
        r#"{"schemaVersion":1,"hosts":[{"id":"x","name":"A","host":"a","port":1,"user":"u"}]}"#,
    ];
    for content in contents {
        let path = temp_path("hosts.json");
        fs::write(&path, content).unwrap();
        let mut store = HostStore::open(path.clone());
        assert!(store.add(input(&host())).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
    }
}

// ---- ~/.ssh/config ----------------------------------------------------------

#[test]
fn the_config_parser_reads_concrete_hosts_only() {
    let text = r#"
# a comment
Include ~/.ssh/other
Host *
    ServerAliveInterval 30

Host web  db   # two aliases
    HostName = srv.example.com
    User "deploy"
    Port 2201
    IdentityFile ~/keys/id_ed25519
    IdentityFile ~/keys/second
    ProxyJump bastion

Host "quoted" *.wild !neg
    HostName q.example.com
Match host x
    User ignored
Host plain
    ProxyJump none
"#;
    let import = parse_config(text, "H");
    let names: Vec<_> = import.hosts.iter().map(|h| h.alias.as_str()).collect();
    assert_eq!(names, ["web", "db", "quoted", "plain"]);
    let web = &import.hosts[0];
    assert_eq!(web.host_name, "srv.example.com");
    assert_eq!(web.user.as_deref(), Some("deploy"));
    assert_eq!(web.port, Some(2201));
    let expected = Path::new("H").join("keys/id_ed25519");
    assert_eq!(web.identity_file.as_deref(), expected.to_str());
    assert_eq!(web.proxy_jump.as_deref(), Some("bastion"));
    assert_eq!(import.hosts[1].host_name, "srv.example.com");
    assert_eq!(import.hosts[2].host_name, "q.example.com");
    assert_eq!(import.hosts[3].host_name, "plain");
    assert_eq!(import.hosts[3].proxy_jump, None);
    assert_eq!(import.hosts[3].user, None);
    assert_eq!(import.notes.len(), 1);
    assert!(import.notes[0].contains("Include"));
    // The identity file does not exist here, which is reported, not hidden.
    assert!(web.problem.is_some());
}

#[test]
fn config_values_that_would_be_options_are_flagged() {
    let import = parse_config(
        "Host evil\n  HostName -oProxyCommand=x\n  User me\n",
        "C:\\",
    );
    assert!(import.hosts[0].problem.is_some());
}

#[test]
fn a_config_over_1_mib_is_refused_and_a_missing_one_is_empty() {
    let home = temp_path("x").parent().unwrap().to_path_buf();
    let home_text = home.to_string_lossy().into_owned();
    assert!(read_config(&home_text).unwrap().hosts.is_empty());
    fs::create_dir_all(home.join(".ssh")).unwrap();
    fs::write(
        home.join(".ssh").join("config"),
        vec![b'#'; 1024 * 1024 + 1],
    )
    .unwrap();
    assert_eq!(
        read_config(&home_text).unwrap_err().code,
        ErrorCode::InvalidInput
    );
    fs::write(
        home.join(".ssh").join("config"),
        "Host a\n HostName a.example.com\n",
    )
    .unwrap();
    assert_eq!(read_config(&home_text).unwrap().hosts.len(), 1);
}

#[test]
fn the_last_error_line_ignores_control_text() {
    let out = b"\x1b[?25lssh: connect to host x port 22: Connection timed out\r\n\x1b]0;title\x07\r\n\x1b[0m\r\n";
    assert_eq!(
        last_error_line(out),
        "ssh: connect to host x port 22: Connection timed out"
    );
    assert_eq!(last_error_line(b""), "");
}

#[test]
fn a_public_key_is_read_from_beside_the_identity_file() {
    let key = temp_path("id_test");
    fs::write(&key, "private").unwrap();
    let identity = key.to_string_lossy().into_owned();
    assert_eq!(public_key(&identity).unwrap_err().code, ErrorCode::NotFound);
    fs::write(
        key.with_file_name("id_test.pub"),
        "ssh-ed25519 AAAA me@box\n",
    )
    .unwrap();
    assert_eq!(public_key(&identity).unwrap(), "ssh-ed25519 AAAA me@box");
}

#[test]
fn quotes_arabic_and_very_long_lines_in_a_config_are_read_or_flagged() {
    let long = "a".repeat(500_000);
    let text = format!(
        "Host \"my host\" خادم \"a#b\" plain#c\n  HostName \"h.example.com\" # \"c\"\n  User \"de ploy\"\nHost {long}\n  User = \"u\"\nHost \"open\n  User x\n"
    );
    let import = parse_config(&text, "H");
    let names: Vec<_> = import.hosts.iter().map(|h| h.alias.as_str()).collect();
    assert_eq!(
        names,
        ["my host", "خادم", "a#b", "plain", long.as_str(), "open"]
    );
    assert!(import.hosts[..4]
        .iter()
        .all(|h| h.host_name == "h.example.com"));
    // A user with a space, and a name of 500,000 characters, can't be added.
    assert!(import.hosts.iter().take(5).all(|h| h.problem.is_some()));
    assert_eq!(import.hosts[4].user.as_deref(), Some("u"));
    assert_eq!(import.hosts[5].user.as_deref(), Some("x"));
}

#[test]
fn an_identity_file_on_a_share_is_refused_before_it_is_looked_at() {
    let file = existing_file();
    let mut h = host();
    h.identity_file = Some(file.clone());
    assert_eq!(problem(&input(&h)), None);
    for shared in [
        format!(r"\localhost\{}$\{}", &file[..1], &file[3..]),
        format!(
            "//localhost/{}$/{}",
            &file[..1],
            file[3..].replace('\\', "/")
        ),
        format!(r"\?\{file}"),
        format!(r"\.\{file}"),
    ] {
        h.identity_file = Some(shared.clone());
        assert!(problem(&input(&h)).is_some(), "{shared}");
    }
}

#[test]
fn a_version_2_file_loads_with_control_off() {
    let path = temp_path("hosts.json");
    let id = uuid::Uuid::new_v4().to_string();
    fs::write(
        &path,
        format!(
            r#"{{"schemaVersion":2,"hosts":[{{"id":"{id}","name":"A","host":"a.example.com","port":22,"user":"me","tmux":"work"}}]}}"#
        ),
    )
    .unwrap();
    let mut store = HostStore::open(path.clone());
    assert!(!store.list()[0].control);
    store.set_control(&id, true).unwrap();
    let saved = fs::read_to_string(&path).unwrap();
    assert!(saved.contains("\"schemaVersion\": 3"), "{saved}");
    let kept = HostStore::open(path).list().remove(0);
    assert!(kept.control);
    assert_eq!(kept.tmux.as_deref(), Some("work"));
}

#[test]
fn control_is_only_set_by_its_switch_and_stays_with_the_server() {
    let mut store = HostStore::open(temp_path("hosts.json"));
    let added = store.add(input(&host())).unwrap().remove(0);
    let on = Host {
        control: true,
        ..added.clone()
    };
    assert!(!store.update(on.clone()).unwrap()[0].control);
    store.set_control(&added.id, true).unwrap();
    // The form sends no `control`: another name keeps the switch.
    let renamed = Host {
        name: "Other".into(),
        ..added.clone()
    };
    assert!(store.update(renamed).unwrap()[0].control);
    let moved = Host {
        host: "other.example.com".into(),
        ..on
    };
    assert!(!store.update(moved).unwrap()[0].control);
    assert_eq!(
        store.set_control("gone", true).unwrap_err().code,
        ErrorCode::NotFound
    );
}
