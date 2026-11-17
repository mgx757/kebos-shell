use super::*;

const A: &str = "6f1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f";

fn folder() -> PathBuf {
    let root = std::env::temp_dir().join(format!("oluza-scrollback-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&root).unwrap();
    root
}

fn candidate(id: &str, started_at: u64, bytes: Vec<u8>) -> Candidate {
    Candidate {
        id: id.into(),
        started_at,
        seq: 1,
        bytes,
    }
}

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

#[test]
fn output_survives_an_encrypted_round_trip_and_is_never_plain_on_disk() {
    let root = folder();
    let store = ScrollbackStore::new(root.join("scrollback"), true);
    let secret = b"export TOKEN=hunter2-very-secret\r\n".to_vec();
    store.save(vec![candidate(A, 1, secret.clone())], 1_800_000_000);
    let path = root.join("scrollback").join(format!("{A}.bin"));
    let on_disk = fs::read(&path).unwrap();
    assert!(on_disk.starts_with(MAGIC));
    assert!(!on_disk.windows(7).any(|w| w == b"hunter2"));
    let saved = store.take(A).unwrap();
    assert_eq!(saved.saved_at, 1_800_000_000);
    assert_eq!(saved.bytes, secret);
    // Read once, then gone.
    assert!(!path.exists());
    assert_eq!(store.take(A), None);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn another_users_or_a_damaged_file_fails_cleanly() {
    let plain = [&7u64.to_le_bytes()[..], b"hello"].concat();
    // Another key stands in for another user: DPAPI refuses it the same way.
    let foreign = [MAGIC.as_slice(), &protect(&plain, b"someone else").unwrap()].concat();
    assert!(decode(&foreign).is_err());
    let mut damaged = encode(7, b"hello").unwrap();
    let middle = damaged.len() / 2;
    damaged[middle] ^= 0xff;
    assert!(decode(&damaged).is_err());
    assert!(decode(b"OLZSB\0\0\x01").is_err());
    assert!(decode(b"plain text").is_err());
    assert!(decode(&encode(7, b"hello").unwrap()).is_ok());

    let root = folder();
    let store = ScrollbackStore::new(root.clone(), true);
    let path = root.join(format!("{A}.bin"));
    fs::write(&path, &damaged).unwrap();
    assert_eq!(store.take(A), None);
    assert!(!path.exists(), "an unreadable file is deleted");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn a_session_keeps_its_last_mebibyte_from_a_line_start() {
    let mut bytes = vec![b'a'; 100];
    bytes.push(b'\n');
    bytes.extend(std::iter::repeat_n(b'b', PER_SESSION));
    let kept = tail(&bytes);
    assert!(kept.len() == PER_SESSION && kept.iter().all(|&b| b == b'b'));
    assert_eq!(tail(b"short"), b"short");
    let mut lines = b"x\n".repeat(PER_SESSION);
    lines.extend_from_slice(b"last");
    let kept = tail(&lines);
    assert!(kept.len() <= PER_SESSION && kept.ends_with(b"last"));
}

#[test]
fn twenty_mebibytes_at_most_and_the_oldest_sessions_go_first() {
    let candidates: Vec<_> = (0..25)
        .map(|n| candidate(&id(n), u64::from(n), vec![b'x'; PER_SESSION]))
        .collect();
    let kept = select(candidates);
    assert_eq!(kept.len(), TOTAL / PER_SESSION);
    let oldest_kept = kept.iter().map(|c| c.started_at).min().unwrap();
    assert_eq!(oldest_kept, 5);

    let root = folder();
    let store = ScrollbackStore::new(root.clone(), true);
    let many: Vec<_> = (0..22)
        .map(|n| candidate(&id(n), u64::from(n), vec![b'y'; PER_SESSION]))
        .collect();
    store.save(many, 1);
    let mut names: Vec<_> = files(&root).into_iter().map(|(id, _)| id).collect();
    names.sort();
    assert_eq!(names.len(), 20);
    assert_eq!(names[0], id(2));
    // A closed tab's file goes at the next save.
    store.save(vec![candidate(&id(21), 21, b"still open".to_vec())], 2);
    assert_eq!(files(&root).len(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn turning_saving_off_deletes_everything_at_once() {
    let root = folder();
    let store = ScrollbackStore::new(root.clone(), true);
    store.save(
        vec![
            candidate(&id(1), 1, b"one".to_vec()),
            candidate(&id(2), 2, b"two".to_vec()),
        ],
        1,
    );
    fs::write(root.join("left-over.bin.tmp"), b"x").unwrap();
    assert_eq!(files(&root).len(), 3);
    store.set_enabled(false);
    assert!(files(&root).is_empty());
    store.save(vec![candidate(&id(3), 3, b"three".to_vec())], 2);
    assert!(files(&root).is_empty(), "nothing is saved while off");
    store.set_enabled(true);
    store.save(vec![candidate(&id(3), 3, b"three".to_vec())], 2);
    assert_eq!(files(&root).len(), 1);
    store.clear();
    assert!(files(&root).is_empty());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn ids_that_could_leave_the_folder_are_refused() {
    for bad in [
        "../secret",
        r"..\..\Windows\win.ini",
        "C:\\x",
        "",
        "6F1C2A3E-8B44-4C55-9D66-0A1B2C3D4E5F",
        "{6f1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f}",
        "6f1c2a3e8b444c559d660a1b2c3d4e5f",
        "6f1c2a3e-8b44-4c55-9d66-0a1b2c3d4e5f/../x",
    ] {
        assert!(!valid_id(bad), "{bad}");
    }
    assert!(valid_id(A));
    let root = folder();
    let store = ScrollbackStore::new(root.join("scrollback"), true);
    fs::write(root.join("outside.bin"), b"not yours").unwrap();
    assert_eq!(store.take("../outside"), None);
    assert!(root.join("outside.bin").exists());
    store.save(vec![candidate("../outside", 1, b"x".to_vec())], 1);
    assert_eq!(fs::read(root.join("outside.bin")).unwrap(), b"not yours");
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_preface_is_the_output_then_a_mode_reset_then_the_divider() {
    let saved = Saved {
        saved_at: 1,
        bytes: b"\x1b[?1049h\x1b[?1000hvim screen\x1b[31mred\x1b[0m".to_vec(),
    };
    let preface = String::from_utf8(preface(
        &saved,
        "Restored output from 2026-11-09 10:00, session restarted",
    ))
    .unwrap();
    let reset = preface.find(MODE_RESET).unwrap();
    let divider = preface.find("──── Restored output from").unwrap();
    assert!(preface.starts_with("\x1b[?1049h\x1b[?1000hvim screen\x1b[31mred"));
    assert!(reset < divider);
    assert!(MODE_RESET.contains("\x1b[?1049l") && MODE_RESET.contains("\x1b[?1000l"));
    assert!(MODE_RESET.contains("\x1b[?25h") && MODE_RESET.contains("\x1b[r"));
    assert!(preface.ends_with(&format!("\x1b[0m\r\n{RESTORE_MARK}")));
}

#[test]
fn a_saved_restore_mark_is_not_replayed() {
    // Output saved from a restored session holds the old mark; only the new
    // preface's mark may arm the terminal.
    let saved = Saved {
        saved_at: 1,
        bytes: format!("old{RESTORE_MARK}\x1b[2Jnew").into_bytes(),
    };
    let preface = String::from_utf8(preface(&saved, "label")).unwrap();
    assert_eq!(preface.matches(RESTORE_MARK).count(), 1);
}

#[test]
fn saved_requests_for_replies_are_not_replayed() {
    let raw = b"a\x1b[6nb\x1b[cc\x1b[>0cd\x1b[18te\x1b[?1$pf\x1b[>qg\x1b]52;c;aGk=\x07h\x1b]11;?\x1b\\i\x1bPq$q\x1b\\j\x1bZk\x1b[1;32mgreen\x1b[0m\x1b]0;title\x07\x1b]8;;https://x\x1b\\l\x1b[12";
    let clean = sanitize(raw);
    assert_eq!(
        clean,
        b"abcdefghijk\x1b[1;32mgreen\x1b[0m\x1b]0;title\x07\x1b]8;;https://x\x1b\\l".to_vec()
    );
}

#[test]
fn eight_bit_c1_controls_are_dropped() {
    // CSI 6n, OSC 52 ended by C1 ST, DCS ended by BEL, and a lone NEL, all in
    // their one-character UTF-8 forms.
    let raw = "a\u{9b}6nb\u{9d}52;c;aGk=\u{9c}c\u{90}q$q\u{07}d\u{85}e".as_bytes();
    let clean = sanitize(raw);
    assert!(
        !clean
            .windows(2)
            .any(|w| w[0] == 0xc2 && (0x80..=0x9f).contains(&w[1])),
        "{clean:?}"
    );
    // What is left is plain text; nothing turns into a request.
    let text = String::from_utf8(clean).unwrap();
    assert_eq!(text, "a6nb52;c;aGk=cq$q\u{07}de");
    // Other characters with a C2 lead byte, and multi-byte text, are kept.
    let kept = "©½ é 中文 مرحبا \u{a0}";
    assert_eq!(sanitize(kept.as_bytes()), kept.as_bytes());
}

#[test]
fn local_time_has_a_date_and_minutes() {
    let text = local_time(1_800_000_000);
    assert_eq!(text.len(), 16, "{text}");
    assert!(text.starts_with("2027-01-1"), "{text}");
}
