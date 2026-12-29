use super::*;

const ID: &str = "00112233445566778899aabbccddeeff";

fn key() -> Vec<u8> {
    let mut key = vec![4u8];
    key.extend((0..64).map(|i| i as u8));
    key
}

fn filled() -> Devices {
    let mut devices = Devices::default();
    assert!(devices.add(ID, "iPhone", &key(), 1_800_000_000).is_some());
    devices
}

/// What the first version of the app wrote. A later version must keep reading it.
const V1_FILE: &str = r#"{
  "schemaVersion": 1,
  "devices": [
    {
      "id": "00112233445566778899aabbccddeeff",
      "name": "iPhone",
      "publicKey": "04000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f",
      "tiers": ["read"],
      "pairedAt": 1800000000,
      "lastSeen": null
    }
  ]
}"#;

#[test]
fn a_file_from_version_one_loads() {
    let devices = parse(V1_FILE.as_bytes()).unwrap();
    assert_eq!(devices.list().len(), 1);
    assert_eq!(devices.find(ID).unwrap().key(), key());
    assert_eq!(devices, filled());
}

#[test]
fn what_is_written_is_read_back_the_same() {
    let mut devices = filled();
    devices.touch(ID, 1_800_000_500);
    assert_eq!(parse(&devices.to_bytes()).unwrap(), devices);
}

#[test]
fn a_newer_file_is_refused_so_the_caller_keeps_it() {
    let newer = V1_FILE.replace("\"schemaVersion\": 1", "\"schemaVersion\": 3");
    assert_eq!(parse(newer.as_bytes()), Err(LoadError::Newer(3)));
}

#[test]
fn a_damaged_file_is_refused() {
    for text in [
        "",
        "not json",
        "[]",
        "{}",
        r#"{"schemaVersion":0,"devices":[]}"#,
        r#"{"schemaVersion":1}"#,
        r#"{"schemaVersion":1,"devices":[],"extra":1}"#,
        &V1_FILE.replace("\"read\"", "\"admin\""),
        &V1_FILE.replace(
            "00112233445566778899aabbccddeeff",
            "ZZ112233445566778899aabbccddeeff",
        ),
        &V1_FILE.replace("\"name\": \"iPhone\"", "\"name\": \"\""),
        &V1_FILE.replace("\"tiers\": [\"read\"]", "\"tiers\": [\"terminalWrite\"]"),
        // A compressed key (33 bytes), and a key that isn't hexadecimal.
        &V1_FILE.replace("\"publicKey\": \"04", "\"publicKey\": \"02"),
        &V1_FILE.replace("040001", "04000g"),
    ] {
        assert_eq!(parse(text.as_bytes()), Err(LoadError::Corrupt), "{text}");
    }
}

#[test]
fn two_devices_with_one_id_are_refused() {
    let mut file: serde_json::Value = serde_json::from_str(V1_FILE).unwrap();
    let device = file["devices"][0].clone();
    file["devices"].as_array_mut().unwrap().push(device);
    assert_eq!(parse(file.to_string().as_bytes()), Err(LoadError::Corrupt));
}

#[test]
fn a_device_starts_with_read_only_and_ids_stay_unique() {
    let mut devices = filled();
    assert_eq!(devices.find(ID).unwrap().tiers, vec![Tier::Read]);
    assert!(devices.add(ID, "Again", &key(), 1).is_none());
}

#[test]
fn the_list_has_a_limit() {
    let mut devices = Devices::default();
    for i in 0..MAX_DEVICES {
        assert!(devices
            .add(&format!("{i:032x}"), "Phone", &key(), 1)
            .is_some());
    }
    assert!(devices
        .add(&format!("{:032x}", 99), "Phone", &key(), 1)
        .is_none());
    assert!(devices.remove(&format!("{:032x}", 0)));
    assert!(devices
        .add(&format!("{:032x}", 99), "Phone", &key(), 1)
        .is_some());
}

#[test]
fn a_device_with_a_bad_key_name_or_id_is_not_added() {
    let mut devices = Devices::default();
    assert!(devices.add("short", "Phone", &key(), 1).is_none());
    assert!(devices.add(ID, "", &key(), 1).is_none());
    assert!(devices.add(ID, "bad\u{7}name", &key(), 1).is_none());
    assert!(devices.add(ID, "Phone", &key()[..33], 1).is_none());
    let mut compressed = key();
    compressed[0] = 2;
    assert!(devices.add(ID, "Phone", &compressed, 1).is_none());
    assert!(devices.list().is_empty());
}

#[test]
fn write_access_needs_the_terminal_and_tiers_are_listed_once_in_order() {
    assert_eq!(normalized(&[Tier::TerminalWrite]), vec![]);
    assert_eq!(
        normalized(&[Tier::TerminalWrite, Tier::Terminal, Tier::Read, Tier::Read]),
        vec![Tier::Read, Tier::Terminal, Tier::TerminalWrite]
    );
    let mut devices = filled();
    assert!(devices.set_tiers(ID, &[Tier::Actions, Tier::TerminalWrite]));
    assert_eq!(devices.find(ID).unwrap().tiers, vec![Tier::Actions]);
    assert!(!devices.set_tiers("nobody", &[Tier::Read]));
}

#[test]
fn removing_a_device_removes_only_that_one() {
    let mut devices = filled();
    assert!(devices
        .add(&format!("{:032x}", 1), "Other", &key(), 2)
        .is_some());
    assert!(devices.remove(ID));
    assert!(!devices.remove(ID));
    assert_eq!(devices.list().len(), 1);
}

#[test]
fn hex_round_trips_and_refuses_capitals_and_odd_lengths() {
    assert_eq!(
        hex_decode(&hex_encode(&[0, 15, 255])),
        Some(vec![0, 15, 255])
    );
    assert_eq!(hex_decode("AB"), None);
    assert_eq!(hex_decode("abc"), None);
    assert_eq!(hex_decode("é1"), None);
}

#[test]
fn the_file_is_version_two_only_while_a_phone_may_answer_agents() {
    // An app from before the tier can still read the file until it is used.
    let version = |devices: &Devices| {
        let file: serde_json::Value = serde_json::from_slice(&devices.to_bytes()).unwrap();
        file["schemaVersion"].as_u64().unwrap()
    };
    let mut devices = parse(V1_FILE.as_bytes()).unwrap();
    assert_eq!(version(&devices), 1);
    assert!(devices.set_tiers(ID, &[Tier::Read, Tier::Approvals]));
    assert_eq!(version(&devices), 2);
    assert_eq!(parse(&devices.to_bytes()).unwrap(), devices);
    assert!(devices.set_tiers(ID, &[Tier::Read]));
    assert_eq!(version(&devices), 1);
}
