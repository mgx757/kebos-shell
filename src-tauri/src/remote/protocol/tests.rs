use super::*;
use proptest::{collection::vec, prelude::*};
use serde_json::Value;

const FRAMES: &str = include_str!("../../../../docs/protocol/vectors/frames.json");
const SIGNING: &str = include_str!("../../../../docs/protocol/vectors/signing.json");

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).unwrap())
        .collect()
}

fn frames() -> Value {
    serde_json::from_str(FRAMES).unwrap()
}

fn signing() -> Value {
    serde_json::from_str(SIGNING).unwrap()
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap().to_owned()
}

#[test]
fn the_limits_in_the_vectors_are_the_ones_in_the_code() {
    let frames = frames();
    assert_eq!(frames["preAuthMax"].as_u64().unwrap(), PRE_AUTH_MAX as u64);
    assert_eq!(frames["maxFrame"].as_u64().unwrap(), MAX_FRAME as u64);
}

#[test]
fn every_valid_frame_reads_as_its_message_and_writes_back_the_same() {
    for case in frames()["valid"].as_array().unwrap() {
        let name = text(case, "name");
        let bytes = unhex(&text(case, "frameHex"));
        let Ok(Some((Parsed::Message(message), used))) = decode(&bytes, MAX_FRAME) else {
            panic!("{name}: not read as a message");
        };
        assert_eq!(used, bytes.len(), "{name}");
        assert_eq!(
            serde_json::to_value(&message).unwrap(),
            case["message"],
            "{name}"
        );
        let again = encode(&message).unwrap();
        let Ok(Some((Parsed::Message(second), _))) = decode(&again, MAX_FRAME) else {
            panic!("{name}: written frame not read");
        };
        assert_eq!(second, message, "{name}");
    }
}

#[test]
fn every_type_has_a_valid_vector() {
    let frames = frames();
    let mut seen: Vec<String> = frames["valid"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| text(&case["message"], "type"))
        .collect();
    seen.sort();
    seen.dedup();
    let mut known: Vec<String> = TYPES.iter().map(|t| (*t).to_owned()).collect();
    known.sort();
    assert_eq!(seen, known);
}

#[test]
fn every_refused_frame_gets_the_outcome_the_specification_gives() {
    for case in frames()["refused"].as_array().unwrap() {
        let name = text(case, "name");
        let bytes = unhex(&text(case, "frameHex"));
        let limit = case["limit"].as_u64().unwrap() as usize;
        let outcome = text(case, "outcome");
        let result = decode(&bytes, limit);
        let id = case["id"].as_u64();
        match outcome.as_str() {
            "size" => assert_eq!(result, Err(FrameError::Size), "{name}"),
            "incomplete" => assert_eq!(result, Ok(None), "{name}"),
            "invalid" => assert_eq!(
                result.map(|r| r.map(|(p, _)| p)),
                Ok(Some(Parsed::Invalid)),
                "{name}"
            ),
            "unknownType" => assert_eq!(
                result.map(|r| r.map(|(p, _)| p)),
                Ok(Some(Parsed::UnknownType { id: id.unwrap() })),
                "{name}"
            ),
            "unsupportedVersion" => assert_eq!(
                result.map(|r| r.map(|(p, _)| p)),
                Ok(Some(Parsed::UnsupportedVersion { id: id.unwrap() })),
                "{name}"
            ),
            other => panic!("{name}: unknown outcome {other}"),
        }
    }
}

#[test]
fn a_frame_is_not_read_until_all_of_it_is_here_and_extra_bytes_are_left() {
    let ping = encode(&Message::new(9, Body::Ping {})).unwrap();
    for cut in 0..ping.len() {
        assert_eq!(decode(&ping[..cut], MAX_FRAME), Ok(None), "cut at {cut}");
    }
    let mut two = ping.clone();
    two.extend_from_slice(&ping);
    let Ok(Some((Parsed::Message(first), used))) = decode(&two, MAX_FRAME) else {
        panic!("not read");
    };
    assert_eq!(first.id, 9);
    assert_eq!(used, ping.len());
}

#[test]
fn a_large_length_is_refused_before_its_data_arrives() {
    let mut bytes = ((PRE_AUTH_MAX + 1) as u32).to_le_bytes().to_vec();
    bytes.push(b'{');
    assert_eq!(decode(&bytes, PRE_AUTH_MAX), Err(FrameError::Size));
}

fn action_of(name: &str) -> transcript::Action {
    match name {
        "project.start" => transcript::Action::ProjectStart,
        "project.stop" => transcript::Action::ProjectStop,
        "project.restart" => transcript::Action::ProjectRestart,
        "logs.read" => transcript::Action::LogsRead,
        "input.open" => transcript::Action::InputOpen,
        "session.create" => transcript::Action::SessionCreate,
        "approval.allow" => transcript::Action::ApprovalAllow,
        "approval.deny" => transcript::Action::ApprovalDeny,
        other => panic!("unknown action {other}"),
    }
}

#[test]
fn the_bytes_a_device_signs_are_the_ones_in_the_vectors_and_their_signatures_verify() {
    let file = signing();
    let public_key = unhex(&text(&file, "publicKeyHex"));
    let device = text(&file, "deviceId");
    let cert: [u8; 32] = unhex(&text(&file, "certSha256Hex")).try_into().unwrap();
    let connection = unhex(&text(&file, "connectionHex"));
    let nonce = unhex(&text(&file, "nonceHex"));
    let token = text(&file, "token");
    for case in file["vectors"].as_array().unwrap() {
        let name = text(case, "name");
        let expected = unhex(&text(case, "bytesHex"));
        let ours = match case["kind"].as_str().unwrap() {
            "auth" => transcript::auth(&cert, &connection, &nonce, &device),
            "pair" => transcript::pair(&cert, &connection, &token, &public_key),
            "action" => {
                let parameters: Vec<String> = case["parameters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| p.as_str().unwrap().to_owned())
                    .collect();
                let refs: Vec<&str> = parameters.iter().map(String::as_str).collect();
                transcript::action(
                    &device,
                    &connection,
                    case["counter"].as_u64().unwrap(),
                    action_of(case["action"].as_str().unwrap()),
                    &refs,
                )
            }
            other => panic!("{name}: unknown kind {other}"),
        };
        assert_eq!(ours.as_deref(), Some(&expected[..]), "{name}: bytes");
        assert!(
            verify(&public_key, &expected, &unhex(&text(case, "signatureHex"))),
            "{name}: signature"
        );
    }
}

#[test]
fn nothing_that_was_changed_verifies() {
    let file = signing();
    let public_key = unhex(&text(&file, "publicKeyHex"));
    for case in file["invalid"].as_array().unwrap() {
        let name = text(case, "name");
        assert!(
            !verify(
                &public_key,
                &unhex(&text(case, "bytesHex")),
                &unhex(&text(case, "signatureHex"))
            ),
            "{name}"
        );
    }
}

#[test]
fn a_key_that_is_not_a_full_p256_point_verifies_nothing() {
    let file = signing();
    let public_key = unhex(&text(&file, "publicKeyHex"));
    let case = &file["vectors"][0];
    let (bytes, signature) = (
        unhex(&text(case, "bytesHex")),
        unhex(&text(case, "signatureHex")),
    );
    assert!(verify(&public_key, &bytes, &signature));
    assert!(!verify(&public_key[..33], &bytes, &signature));
    assert!(!verify(&[], &bytes, &signature));
    let mut off_curve = public_key.clone();
    off_curve[64] ^= 1;
    assert!(!verify(&off_curve, &bytes, &signature));
}

#[test]
fn a_transcript_refuses_inputs_of_the_wrong_size() {
    let cert = [0u8; 32];
    let device = "00112233445566778899aabbccddeeff";
    assert!(transcript::auth(&cert, &[0; 15], &[0; 32], device).is_none());
    assert!(transcript::auth(&cert, &[0; 16], &[0; 31], device).is_none());
    assert!(transcript::auth(&cert, &[0; 16], &[0; 32], "00").is_none());
    assert!(transcript::action(
        device,
        &[0; 16],
        1,
        transcript::Action::ProjectStart,
        &[&"a".repeat(70_000)]
    )
    .is_none());
}

proptest! {
    /// Whatever arrives, reading it ends in a value, never a panic, and a frame
    /// never claims more bytes than it was given.
    #[test]
    fn arbitrary_bytes_never_panic_and_never_overrun(bytes in vec(any::<u8>(), 0..300), limit in 1usize..400) {
        if let Ok(Some((_, used))) = decode(&bytes, limit) {
            prop_assert!(used <= bytes.len());
            prop_assert!(used > 4);
        }
    }
}
