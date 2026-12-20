//! `devices.json`: the phones that may connect, with the public key of each.
//! Public keys only: a planted entry lets in whoever owns the matching private
//! key and nobody else (threat model, 3c). The file is versioned like
//! `projects.json`: [`parse`] upgrades an older file, and refuses a newer or
//! damaged one without losing it, so the caller keeps it and writes nothing.
use super::protocol::{device_id_bytes, Tier};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The `devices.json` schema this version reads and writes.
pub const SCHEMA_VERSION: u32 = 1;
/// Most phones paired at once.
pub const MAX_DEVICES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Device {
    /// 32 lower-case hexadecimal characters.
    pub id: String,
    pub name: String,
    /// The 65-byte uncompressed P-256 point, in lower-case hexadecimal.
    pub public_key: String,
    pub tiers: Vec<Tier>,
    /// Unix seconds.
    pub paired_at: u64,
    pub last_seen: Option<u64>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct File {
    schema_version: u32,
    devices: Vec<Device>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LoadError {
    /// Not JSON, or not a list of valid devices.
    Corrupt,
    /// Written by a newer app.
    Newer(u32),
}

pub fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hex_decode(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len() / 2)
        .map(|i| {
            let pair = text.get(i * 2..i * 2 + 2)?;
            if pair
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                u8::from_str_radix(pair, 16).ok()
            } else {
                None
            }
        })
        .collect()
}

/// `terminalWrite` means nothing without `terminal`, and `terminalCreate` nothing
/// without both; each tier is listed once,
/// in a fixed order.
pub fn normalized(tiers: &[Tier]) -> Vec<Tier> {
    let has = |tier| tiers.contains(&tier);
    let mut out = Vec::new();
    for tier in [
        Tier::Read,
        Tier::Actions,
        Tier::Terminal,
        Tier::TerminalWrite,
        Tier::TerminalCreate,
    ] {
        let allowed = match tier {
            Tier::TerminalWrite => has(Tier::TerminalWrite) && has(Tier::Terminal),
            Tier::TerminalCreate => {
                has(Tier::TerminalCreate) && has(Tier::TerminalWrite) && has(Tier::Terminal)
            }
            other => has(other),
        };
        if allowed {
            out.push(tier);
        }
    }
    out
}

impl Device {
    /// The public key as bytes. A device that is in a [`Devices`] always has one.
    pub fn key(&self) -> Vec<u8> {
        hex_decode(&self.public_key).unwrap_or_default()
    }

    fn valid(&self) -> bool {
        device_id_bytes(&self.id).is_some()
            && !self.name.is_empty()
            && self.name.chars().count() <= 64
            && self.name.chars().all(|c| !c.is_control())
            && hex_decode(&self.public_key).is_some_and(|k| k.len() == 65 && k[0] == 4)
            && self.tiers == normalized(&self.tiers)
    }
}

/// The paired phones.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Devices {
    list: Vec<Device>,
}

/// One migration step: version `from` to `from + 1`. There is none yet; the
/// first one goes here, with a test that loads a file from the version before.
fn migrate(from: u32, _value: Value) -> Result<Value, String> {
    Err(format!("no upgrade from schema version {from}"))
}

/// The devices in `data`, upgraded if it is older.
pub fn parse(data: &[u8]) -> Result<Devices, LoadError> {
    let mut value: Value = serde_json::from_slice(data).map_err(|_| LoadError::Corrupt)?;
    let found = value
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|&v| v >= 1)
        .ok_or(LoadError::Corrupt)?;
    if found > SCHEMA_VERSION {
        return Err(LoadError::Newer(found));
    }
    for version in found..SCHEMA_VERSION {
        value = migrate(version, value).map_err(|_| LoadError::Corrupt)?;
    }
    let file: File = serde_json::from_value(value).map_err(|_| LoadError::Corrupt)?;
    let mut seen = std::collections::HashSet::new();
    let sound = file.devices.len() <= MAX_DEVICES
        && file
            .devices
            .iter()
            .all(|d| d.valid() && seen.insert(d.id.clone()));
    if sound {
        Ok(Devices { list: file.devices })
    } else {
        Err(LoadError::Corrupt)
    }
}

impl Devices {
    pub fn list(&self) -> &[Device] {
        &self.list
    }

    pub fn find(&self, id: &str) -> Option<&Device> {
        self.list.iter().find(|d| d.id == id)
    }

    /// What goes in the file.
    pub fn to_bytes(&self) -> Vec<u8> {
        let file = File {
            schema_version: SCHEMA_VERSION,
            devices: self.list.clone(),
        };
        // A list of plain strings and numbers can't fail to serialize.
        serde_json::to_vec_pretty(&file).unwrap_or_default()
    }

    /// Adds a phone with the `read` tier only. `None` when the list is full, the
    /// id is taken, or something about the device isn't valid.
    pub fn add(&mut self, id: &str, name: &str, public_key: &[u8], now: u64) -> Option<&Device> {
        let device = Device {
            id: id.to_owned(),
            name: name.to_owned(),
            public_key: hex_encode(public_key),
            tiers: vec![Tier::Read],
            paired_at: now,
            last_seen: None,
        };
        if self.list.len() >= MAX_DEVICES || self.find(id).is_some() || !device.valid() {
            return None;
        }
        self.list.push(device);
        self.list.last()
    }

    /// Removes a phone. Whether there was one.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.list.len();
        self.list.retain(|d| d.id != id);
        self.list.len() != before
    }

    /// Sets what a phone may do. Whether the phone exists.
    pub fn set_tiers(&mut self, id: &str, tiers: &[Tier]) -> bool {
        match self.list.iter_mut().find(|d| d.id == id) {
            Some(device) => {
                device.tiers = normalized(tiers);
                true
            }
            None => false,
        }
    }

    pub fn touch(&mut self, id: &str, now: u64) {
        if let Some(device) = self.list.iter_mut().find(|d| d.id == id) {
            device.last_seen = Some(now);
        }
    }
}

#[cfg(test)]
mod tests;
