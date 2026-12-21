use super::*;

fn test_root() -> PathBuf {
    std::env::temp_dir().join(format!("oluza-logs-{}", uuid::Uuid::new_v4()))
}

fn project() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn start(store: &LogStore, project: &str, at: u64) -> (RunLog, String) {
    let session = uuid::Uuid::new_v4().to_string();
    let run = store
        .start_run(project, &session, at, "npm run dev", Shell::Powershell, &[])
        .unwrap();
    (run, format!("{}-{session}", utc_stamp(at)))
}

fn wait_ended(store: &LogStore, project: &str, log_id: &str) -> RunLogInfo {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let found = store
            .list(project)
            .unwrap()
            .into_iter()
            .find(|r| r.log_id == log_id && r.meta.ended_at.is_some());
        if let Some(found) = found {
            return found;
        }
        assert!(Instant::now() < deadline, "run {log_id} never finished");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Retention runs just after the final metadata write, so poll for its result.
fn wait_for_runs(store: &LogStore, project: &str, expected: &[String]) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let ids: Vec<_> = store
            .list(project)
            .unwrap()
            .into_iter()
            .map(|r| r.log_id)
            .collect();
        if ids == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "runs are {ids:?}, wanted {expected:?}"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn stamps_are_utc_and_sortable() {
    assert_eq!(utc_stamp(0), "19700101T000000Z");
    assert_eq!(utc_stamp(1_700_000_000), "20231114T221320Z");
    assert_eq!(utc_stamp(951_782_400), "20000229T000000Z");
}

#[test]
fn run_output_is_saved_with_metadata() {
    let store = LogStore::new(test_root());
    let id = project();
    let (run, log_id) = start(&store, &id, 1_700_000_000);
    // The start-of-run metadata already exists and has no end.
    let early = store.list(&id).unwrap();
    assert_eq!(early[0].meta.ended_at, None);
    run.write(b"\x1b[32mhello\x1b[0m\r\n");
    run.write("项目 ok\r\n".as_bytes());
    run.finish(Some(3));
    let info = wait_ended(&store, &id, &log_id);
    assert_eq!(info.meta.exit_code, Some(3));
    assert_eq!(info.meta.command, "npm run dev");
    assert_eq!(info.meta.shell, Shell::Powershell);
    assert!(!info.meta.truncated && !info.meta.interrupted);
    let raw = fs::read(store.root.join(&id).join(format!("{log_id}.log"))).unwrap();
    assert_eq!(
        raw,
        b"\x1b[32mhello\x1b[0m\r\n\xe9\xa1\xb9\xe7\x9b\xae ok\r\n"
    );
    assert_eq!(info.meta.bytes, raw.len() as u64);
    let read = store.read(&id, &log_id).unwrap();
    assert!(read.text.contains("hello") && !read.truncated_head);
    fs::remove_dir_all(&store.root).unwrap();
}

#[test]
fn a_run_stops_at_its_size_limit_and_is_marked_truncated() {
    let limits = Limits {
        run_bytes: 1_000,
        ..Limits::default()
    };
    let store = LogStore::with_limits(test_root(), limits);
    let id = project();
    let (run, log_id) = start(&store, &id, 1_700_000_000);
    for _ in 0..30 {
        run.write(&[b'Q'; 100]);
    }
    run.finish(Some(0));
    let info = wait_ended(&store, &id, &log_id);
    assert!(info.meta.truncated);
    let raw = fs::read(store.root.join(&id).join(format!("{log_id}.log"))).unwrap();
    assert_eq!(raw.iter().filter(|&&b| b == b'Q').count(), 1_000);
    assert!(String::from_utf8_lossy(&raw).contains("size limit reached"));
    fs::remove_dir_all(&store.root).unwrap();
}

#[test]
fn a_full_queue_drops_bytes_and_reports_exactly_how_many() {
    let limits = Limits {
        queue_messages: 2,
        ..Limits::default()
    };
    let store = LogStore::with_limits(test_root(), limits);
    let id = project();
    let (run, log_id) = start(&store, &id, 1_700_000_000);
    let sent = 20_000u64;
    for _ in 0..sent / 10 {
        run.write(&[b'Q'; 10]);
    }
    run.finish(Some(0));
    wait_ended(&store, &id, &log_id);
    let raw = fs::read(store.root.join(&id).join(format!("{log_id}.log"))).unwrap();
    let text = String::from_utf8_lossy(&raw);
    let saved = raw.iter().filter(|&&b| b == b'Q').count() as u64;
    let reported: u64 = text
        .split("[OLUZA: ")
        .skip(1)
        .filter_map(|part| part.split(" bytes not saved").next()?.parse::<u64>().ok())
        .sum();
    assert_eq!(saved + reported, sent, "{text}");
    fs::remove_dir_all(&store.root).unwrap();
}

#[test]
fn retention_keeps_the_newest_runs_and_respects_the_size_cap() {
    let limits = Limits {
        keep_runs: 3,
        ..Limits::default()
    };
    let store = LogStore::with_limits(test_root(), limits);
    let id = project();
    let mut ids = vec![];
    for index in 0..5 {
        let (run, log_id) = start(&store, &id, 1_700_000_000 + index);
        run.write(b"output\r\n");
        run.finish(Some(0));
        wait_ended(&store, &id, &log_id);
        ids.push(log_id);
    }
    wait_for_runs(
        &store,
        &id,
        &[ids[4].clone(), ids[3].clone(), ids[2].clone()],
    );
    assert!(!store
        .root
        .join(&id)
        .join(format!("{}.log", ids[0]))
        .exists());
    fs::remove_dir_all(&store.root).unwrap();

    let limits = Limits {
        project_bytes: 1_000,
        ..Limits::default()
    };
    let store = LogStore::with_limits(test_root(), limits);
    let mut ids = vec![];
    for index in 0..3 {
        let (run, log_id) = start(&store, &id, 1_700_000_000 + index);
        run.write(&[b'Q'; 900]);
        run.finish(Some(0));
        wait_ended(&store, &id, &log_id);
        ids.push(log_id);
    }
    wait_for_runs(&store, &id, &[ids[2].clone()]);
    fs::remove_dir_all(&store.root).unwrap();
}

#[test]
fn reading_rejects_traversal_absolute_paths_and_other_projects() {
    let store = LogStore::new(test_root());
    let (mine, other) = (project(), project());
    let (run, log_id) = start(&store, &mine, 1_700_000_000);
    run.write(b"secret\r\n");
    run.finish(Some(0));
    wait_ended(&store, &mine, &log_id);
    assert!(store.read(&mine, &log_id).is_ok());
    let parent_of_id = format!("..\\{log_id}");
    let with_extension = format!("{log_id}.log");
    for bad in [
        "..\\..\\projects",
        "../projects",
        "C:\\Windows\\win",
        "\\\\server\\share\\x",
        parent_of_id.as_str(),
        with_extension.as_str(),
        "",
    ] {
        assert!(store.read(&mine, bad).is_err(), "accepted log id {bad:?}");
    }
    let nested = format!("{mine}\\..");
    for bad in ["..", "..\\", "C:\\", nested.as_str()] {
        assert!(
            store.read(bad, &log_id).is_err(),
            "accepted project {bad:?}"
        );
        assert!(store.list(bad).is_err());
        assert!(store.folder(bad).is_err());
    }
    // Another project's ID cannot reach this run's file.
    assert!(store.read(&other, &log_id).is_err());
    fs::remove_dir_all(&store.root).unwrap();
}

#[test]
fn reading_returns_only_the_tail_from_a_line_boundary() {
    let limits = Limits {
        read_tail_bytes: 1_000,
        // Large enough that this burst of small writes is never dropped.
        queue_messages: 4_096,
        ..Limits::default()
    };
    let store = LogStore::with_limits(test_root(), limits);
    let id = project();
    let (run, log_id) = start(&store, &id, 1_700_000_000);
    for line in 0..500 {
        run.write(format!("line {line:04}\n").as_bytes());
    }
    run.finish(Some(0));
    wait_ended(&store, &id, &log_id);
    let read = store.read(&id, &log_id).unwrap();
    assert!(read.truncated_head);
    assert!(read.text.len() <= 1_000);
    assert!(read.text.starts_with("line ") && read.text.ends_with("line 0499\n"));
    fs::remove_dir_all(&store.root).unwrap();
}

#[test]
fn a_range_of_a_log_comes_back_in_pieces_that_join_to_the_whole() {
    let store = LogStore::new(test_root());
    let id = project();
    let (run, log_id) = start(&store, &id, 1_700_000_000);
    let text: Vec<u8> = (0..1_000u32)
        .flat_map(|n| format!("{n:04}\n").into_bytes())
        .collect();
    run.write(&text);
    run.finish(Some(0));
    wait_ended(&store, &id, &log_id);

    let mut joined = Vec::new();
    let mut offset = 0u64;
    loop {
        let (piece, end) = store.read_range(&id, &log_id, offset, 777).unwrap();
        assert!(piece.len() <= 777);
        offset += piece.len() as u64;
        joined.extend(piece);
        if end {
            break;
        }
    }
    assert_eq!(joined, text);
    // Past the end is an empty, final piece rather than an error.
    assert_eq!(
        store.read_range(&id, &log_id, offset + 50, 10).unwrap(),
        (Vec::new(), true)
    );
    // A piece that stops exactly at the end says so.
    let (piece, end) = store.read_range(&id, &log_id, offset - 5, 5).unwrap();
    assert_eq!((piece.len(), end), (5, true));
    fs::remove_dir_all(&store.root).unwrap();
}

#[test]
fn a_range_refuses_what_a_full_read_refuses() {
    let store = LogStore::new(test_root());
    let (id, other) = (project(), project());
    let (run, log_id) = start(&store, &id, 1_700_000_000);
    run.write(b"x");
    run.finish(Some(0));
    wait_ended(&store, &id, &log_id);
    assert!(store.read_range("..", &log_id, 0, 10).is_err());
    assert!(store.read_range(&id, "../x", 0, 10).is_err());
    assert!(store.read_range(&id, "C:\\x", 0, 10).is_err());
    assert!(store.read_range(&other, &log_id, 0, 10).is_err());
    fs::remove_dir_all(&store.root).unwrap();
}

#[test]
fn removing_a_project_deletes_only_its_logs() {
    let store = LogStore::new(test_root());
    let (gone, kept) = (project(), project());
    for id in [&gone, &kept] {
        let (run, log_id) = start(&store, id, 1_700_000_000);
        run.write(b"x");
        run.finish(Some(0));
        wait_ended(&store, id, &log_id);
    }
    store.remove_project(&gone).unwrap();
    assert!(!store.root.join(&gone).exists());
    assert!(store.list(&gone).unwrap().is_empty());
    assert_eq!(store.list(&kept).unwrap().len(), 1);
    store.remove_project(&gone).unwrap();
    assert!(store.remove_project("..").is_err());
    fs::remove_dir_all(&store.root).unwrap();
}

#[test]
fn startup_marks_unfinished_runs_interrupted() {
    let store = LogStore::new(test_root());
    let id = project();
    let (dead, dead_id) = start(&store, &id, 1_700_000_000);
    dead.write(b"partial");
    // A killed app never finishes its run; leaking the handle keeps the writer waiting.
    std::mem::forget(dead);
    let (done, done_id) = start(&store, &id, 1_700_000_100);
    done.finish(Some(0));
    wait_ended(&store, &id, &done_id);
    fs::write(store.root.join(&id).join("stray.json.tmp"), "x").unwrap();
    fs::write(
        store
            .root
            .join(&id)
            .join(format!("{}-{}.log", utc_stamp(5), uuid::Uuid::new_v4())),
        "orphan",
    )
    .unwrap();
    store.recover_and_prune();
    let runs = store.list(&id).unwrap();
    let dead_run = runs.iter().find(|r| r.log_id == dead_id).unwrap();
    assert!(dead_run.meta.interrupted && dead_run.meta.ended_at.is_none());
    let done_run = runs.iter().find(|r| r.log_id == done_id).unwrap();
    assert!(!done_run.meta.interrupted && done_run.meta.ended_at.is_some());
    assert!(!store.root.join(&id).join("stray.json.tmp").exists());
    assert_eq!(fs::read_dir(store.root.join(&id)).unwrap().count(), 4);
}

#[test]
fn run_metadata_has_a_schema_version_and_old_files_read_as_1() {
    let store = LogStore::new(test_root());
    let id = project();
    let (run, log_id) = start(&store, &id, 1_700_000_000);
    run.finish(Some(0));
    wait_ended(&store, &id, &log_id);
    let path = store.root.join(&id).join(format!("{log_id}.json"));
    let written: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(written["schemaVersion"], 1);
    // Exactly what 0.2.0 wrote: no schemaVersion field.
    let old_id = format!("{}-{}", utc_stamp(1_600_000_000), uuid::Uuid::new_v4());
    fs::write(
        store.root.join(&id).join(format!("{old_id}.json")),
        r#"{"startedAt":1600000000,"endedAt":1600000005,"exitCode":0,"bytes":0,"truncated":false,"command":"npm test","shell":"cmd","interrupted":false}"#,
    )
    .unwrap();
    fs::write(store.root.join(&id).join(format!("{old_id}.log")), "").unwrap();
    let old = store
        .list(&id)
        .unwrap()
        .into_iter()
        .find(|r| r.log_id == old_id)
        .unwrap();
    assert_eq!(old.meta.schema_version, 1);
    assert_eq!(old.meta.command, "npm test");
    fs::remove_dir_all(&store.root).unwrap();
}

fn redacted_by_chunks(secrets: &[&str], chunks: &[&str]) -> String {
    let secrets: Vec<String> = secrets.iter().map(|s| s.to_string()).collect();
    let mut redactor = Redactor::new(&secrets);
    let mut output: Vec<u8> = chunks
        .iter()
        .flat_map(|c| redactor.feed(c.as_bytes()))
        .collect();
    output.extend(redactor.finish());
    String::from_utf8(output).unwrap()
}

#[test]
fn exact_secret_values_are_masked_at_any_chunk_boundary() {
    let text = "token=hunter2-long; again hunter2-long.";
    let expected = "token=••••••; again ••••••.";
    assert_eq!(redacted_by_chunks(&["hunter2-long"], &[text]), expected);
    // Split at every byte position, then one byte at a time.
    for split in 1..text.len() {
        let (a, b) = text.split_at(split);
        assert_eq!(redacted_by_chunks(&["hunter2-long"], &[a, b]), expected);
    }
    let bytes: Vec<String> = text.chars().map(String::from).collect();
    let chunks: Vec<&str> = bytes.iter().map(String::as_str).collect();
    assert_eq!(redacted_by_chunks(&["hunter2-long"], &chunks), expected);
}

#[test]
fn only_exact_values_of_six_characters_or_more_are_masked() {
    // Five characters: too short, and would match ordinary words.
    assert_eq!(redacted_by_chunks(&["abcde"], &["abcde"]), "abcde");
    assert_eq!(redacted_by_chunks(&["abcdef"], &["abcdef"]), "••••••");
    // Six characters, more bytes: counted in characters.
    assert_eq!(
        redacted_by_chunks(&["项目项目项目"], &["x项目项目项目y"]),
        "x••••••y"
    );
    // A near miss comes through unchanged, and in order.
    assert_eq!(
        redacted_by_chunks(&["abcdefgh"], &["abcdefg", "X abcdef"]),
        "abcdefgX abcdef"
    );
    // A false start inside a real one.
    assert_eq!(
        redacted_by_chunks(&["aaab12"], &["aa", "aaab12"]),
        "aa••••••"
    );
}

#[test]
fn a_value_that_contains_another_is_masked_whole() {
    assert_eq!(
        redacted_by_chunks(&["secret", "secret-longer"], &["<secret-longer> <secret>"]),
        "<••••••> <••••••>"
    );
}

#[test]
fn a_run_log_saves_the_mask_and_the_terminal_text_around_it() {
    let root = test_root();
    let store = LogStore::new(root.clone());
    let project = uuid::Uuid::new_v4().to_string();
    let session = uuid::Uuid::new_v4().to_string();
    let run = store
        .start_run(
            &project,
            &session,
            1_700_000_000,
            "run",
            Shell::Cmd,
            &["super-secret".to_string()],
        )
        .unwrap();
    run.write(b"before super-");
    run.write(b"secret after");
    run.finish(Some(0));
    let log_id = format!("{}-{session}", utc_stamp(1_700_000_000));
    wait_ended(&store, &project, &log_id);
    let log = store.read(&project, &log_id).unwrap().text;
    assert_eq!(log, "before •••••• after");
    fs::remove_dir_all(root).unwrap();
}

const VALID_LOG_ID: &str = "20260101T000000Z-11111111-2222-4333-8444-555555555555";

#[test]
fn a_log_id_of_the_right_length_with_a_wide_character_is_refused() {
    // 53 bytes, with a multi-byte character across every offset the check slices at.
    for at in 0..=VALID_LOG_ID.len() - 2 {
        let id = format!("{}é{}", &VALID_LOG_ID[..at], &VALID_LOG_ID[at + 2..]);
        assert_eq!(id.len(), VALID_LOG_ID.len());
        assert_eq!(
            check_log_id(&id).unwrap_err().code,
            crate::error::ErrorCode::InvalidInput,
            "{id}"
        );
    }
}

proptest::proptest! {
    #![proptest_config(crate::proptest_support::config())]

    #[test]
    fn any_text_is_a_plain_log_id_or_an_app_error(id in "\\PC{0,64}") {
        match check_log_id(&id) {
            Ok(()) => proptest::prop_assert!(id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')),
            Err(error) => proptest::prop_assert_eq!(error.code, crate::error::ErrorCode::InvalidInput),
        }
    }

    /// Damage a valid id anywhere: only hex and digits for each other can pass.
    #[test]
    fn a_changed_log_id_stays_a_plain_name(at in 0..VALID_LOG_ID.len(), with in proptest::char::any()) {
        let mut id = VALID_LOG_ID.to_string();
        id.replace_range(at..=at, &with.to_string());
        if check_log_id(&id).is_ok() {
            proptest::prop_assert_eq!(id.len(), VALID_LOG_ID.len());
            proptest::prop_assert!(!id.contains(['/', '\\', '.', ':']));
        }
    }

    #[test]
    fn reading_a_path_never_leaves_the_project(depth in 1usize..6, name in "[a-z]{1,8}") {
        let store = LogStore::new(test_root());
        let id = format!("{}{name}", r"..\".repeat(depth));
        let error = store.read(&project(), &id).unwrap_err();
        proptest::prop_assert_eq!(error.code, crate::error::ErrorCode::InvalidInput);
    }
}
