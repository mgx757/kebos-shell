//! What the property tests share: the config, and input that gets past a parser's
//! first check. Random bytes rarely form JSON, and random JSON rarely has the right
//! field names, so most of the interesting paths need a nearly valid document.
use proptest::{collection, prelude::*, sample::Index};
use serde_json::{Map, Value};

/// A failure prints its input, which a test can then keep. Nothing is written
/// to the source tree.
pub fn config() -> ProptestConfig {
    ProptestConfig {
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

fn field_name() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("schemaVersion".to_string()),
        Just("projects".to_string()),
        Just("settings".to_string()),
        Just("env".to_string()),
        Just("id".to_string()),
        Just("type".to_string()),
        "\\PC{0,8}",
    ]
}

/// Any JSON value, a few levels deep.
pub fn any_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        "\\PC{0,16}".prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 48, 6, |inner| {
        prop_oneof![
            collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            collection::vec((field_name(), inner), 0..6)
                .prop_map(|fields| Value::Object(fields.into_iter().collect::<Map<_, _>>())),
        ]
    })
}

/// How many values `value` holds, itself included.
fn count(value: &Value) -> usize {
    1 + match value {
        Value::Array(items) => items.iter().map(count).sum(),
        Value::Object(fields) => fields.values().map(count).sum(),
        _ => 0,
    }
}

/// Replaces the `target`th value of `value`, depth first.
fn replace(value: &mut Value, target: &mut usize, with: &Value) {
    if *target == 0 {
        *value = with.clone();
        return;
    }
    *target -= 1;
    let children: Vec<&mut Value> = match value {
        Value::Array(items) => items.iter_mut().collect(),
        Value::Object(fields) => fields.values_mut().collect(),
        _ => vec![],
    };
    for child in children {
        let size = count(child);
        if *target < size {
            replace(child, target, with);
            return;
        }
        *target -= size;
    }
}

/// The bytes of `valid` with one value swapped for any JSON, then up to four bytes
/// changed and the end possibly cut off.
pub fn damaged(valid: Value) -> impl Strategy<Value = Vec<u8>> {
    (
        any::<Index>(),
        any_json(),
        collection::vec((any::<Index>(), any::<u8>()), 0..4),
        any::<Index>(),
        any::<bool>(),
    )
        .prop_map(move |(place, with, changes, cut, truncate)| {
            let mut document = valid.clone();
            let mut target = place.index(count(&document));
            replace(&mut document, &mut target, &with);
            let mut bytes = serde_json::to_vec(&document).unwrap_or_default();
            if !bytes.is_empty() {
                for (at, byte) in changes {
                    let at = at.index(bytes.len());
                    bytes[at] = byte;
                }
                if truncate {
                    bytes.truncate(cut.index(bytes.len()));
                }
            }
            bytes
        })
}
