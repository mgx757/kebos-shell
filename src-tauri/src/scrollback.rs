//! `scrollback/<sessionId>.bin`: the recent output of ordinary tabs, kept across
//! a restart and shown again above the new prompt.
//!
//! Terminal output can hold secrets, so every file is encrypted with DPAPI for
//! the current user (with an entropy value of this app's own) and nothing is
//! ever written in plain text. A file is read once, when its tab is restored,
//! and deleted straight after. Administrator, SSH and pinned sessions are never
//! saved; the caller decides which sessions are offered.
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    fs, io,
    path::{Path, PathBuf},
};

/// The most kept per session: its newest output.
pub const PER_SESSION: usize = 1024 * 1024;
/// The most kept in all; the oldest sessions are dropped first.
pub const TOTAL: usize = 20 * 1024 * 1024;
/// "OLZSB", then the format version.
const MAGIC: &[u8; 8] = b"OLZSB\0\0\x01";
const ENTROPY: &[u8] = b"OLUZA Shell saved terminal output v1";

/// One session's output, offered for saving.
pub struct Candidate {
    pub id: String,
    pub started_at: u64,
    /// The engine's sequence number of the newest chunk, so unchanged output
    /// isn't encrypted and written again.
    pub seq: u64,
    pub bytes: Vec<u8>,
}

/// What a restored tab gets back.
#[derive(Debug, PartialEq, Eq)]
pub struct Saved {
    /// Unix seconds.
    pub saved_at: u64,
    pub bytes: Vec<u8>,
}

/// A session id as the engine makes them: a lowercase, hyphenated UUID. Nothing
/// else can name a file, so no id can reach outside the folder.
pub fn valid_id(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|uuid| uuid.hyphenated().to_string() == id)
}

/// The last `PER_SESSION` bytes, starting after a line break when the cut falls
/// inside a line, so nothing begins in the middle of a sequence or a character.
pub fn tail(bytes: &[u8]) -> &[u8] {
    if bytes.len() <= PER_SESSION {
        return bytes;
    }
    let cut = &bytes[bytes.len() - PER_SESSION..];
    match cut.iter().position(|&b| b == b'\n') {
        Some(newline) => &cut[newline + 1..],
        None => cut,
    }
}

/// The sessions to keep, newest first, within `TOTAL`. Once one doesn't fit,
/// it and every older one are dropped.
pub fn select(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by_key(|c| std::cmp::Reverse(c.started_at));
    let mut total = 0usize;
    let mut kept = Vec::new();
    for candidate in candidates {
        total += candidate.bytes.len();
        if total > TOTAL {
            break;
        }
        kept.push(candidate);
    }
    kept
}

/// Removes what would make the terminal answer, or act outside itself, when the
/// saved output is written again: device and window reports (whose answers
/// would be typed into the new shell), clipboard writes, and device control
/// strings. Everything else, colours included, is kept.
pub fn sanitize(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != 0x1b {
            out.push(bytes[i]);
            i += 1;
            continue;
        }
        let Some(&kind) = bytes.get(i + 1) else {
            break;
        };
        match kind {
            b'[' => {
                let start = i;
                let mut j = i + 2;
                while j < bytes.len() && !(0x40..=0x7e).contains(&bytes[j]) {
                    j += 1;
                }
                if j >= bytes.len() {
                    break;
                }
                let sequence = &bytes[start..=j];
                if !is_report_request(&sequence[2..sequence.len() - 1], bytes[j]) {
                    out.extend_from_slice(sequence);
                }
                i = j + 1;
            }
            b']' | b'P' | b'_' | b'^' | b'X' => {
                let body_start = i + 2;
                let mut j = body_start;
                let end = loop {
                    match bytes.get(j) {
                        None => break None,
                        Some(0x07) => break Some((j, j + 1)),
                        Some(0x1b) if bytes.get(j + 1) == Some(&b'\\') => break Some((j, j + 2)),
                        Some(_) => j += 1,
                    }
                };
                let Some((body_end, next)) = end else {
                    break;
                };
                let body = &bytes[body_start..body_end];
                // An old restore mark would arm the terminal for the wrong clear.
                let mark = &bytes[i..next] == RESTORE_MARK.as_bytes();
                if kind == b']' && !is_osc_request(body) && !mark {
                    out.extend_from_slice(&bytes[i..next]);
                }
                i = next;
            }
            // DECID asks for the device attributes.
            b'Z' => i += 2,
            _ => {
                out.extend_from_slice(&bytes[i..i + 2]);
                i += 2;
            }
        }
    }
    out
}

/// A CSI sequence (parameters and intermediates, then the final byte) that
/// makes the terminal send something back.
fn is_report_request(middle: &[u8], last: u8) -> bool {
    match last {
        // Device attributes, status reports, window reports, DECREQTPARM.
        b'c' | b'n' | b't' | b'x' => true,
        // XTVERSION.
        b'q' => middle.first() == Some(&b'>'),
        // DECRQM.
        b'p' => middle.last() == Some(&b'$'),
        // Kitty keyboard flags.
        b'u' => middle.first() == Some(&b'?'),
        _ => false,
    }
}

/// An OSC that asks for a colour or touches the clipboard.
fn is_osc_request(body: &[u8]) -> bool {
    body.starts_with(b"52;") || body.ends_with(b"?") || body.windows(2).any(|w| w == b";?")
}

/// Puts the terminal back to its everyday modes, so a full-screen program that
/// was running when the output was saved can't leave the new shell's tab
/// broken: the main screen, no mouse reports, a visible cursor, normal keys,
/// the whole screen as the scroll region and plain text.
pub const MODE_RESET: &str = concat!(
    "\x18",
    "\x1b[?1049l\x1b[?1047l\x1b[?47l",
    "\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1005l\x1b[?1006l\x1b[?1015l\x1b[?1004l",
    "\x1b[?2004l\x1b[?2026l",
    "\x1b[?1l\x1b>",
    "\x1b[?25h\x1b[0 q",
    "\x1b[?6l\x1b[?7h\x1b[4l\x1b[r",
    "\x1b(B\x1b[0m",
);

/// A private OSC that ends the restored output. The terminal keeps the screen
/// in scrollback on the first `ESC[2J` after it (ConPTY clears the screen when
/// the new shell starts); later clears erase as usual. Keep in step with
/// `RESTORE_MARK` in `src/components/TerminalView.tsx`.
pub const RESTORE_MARK: &str = "\x1b]7701;restored\x07";

/// What goes ahead of the new shell's output: the saved bytes, the mode reset,
/// a dim divider with `label` (the "restored output" line, always English
/// because xterm can't shape Arabic) and the restore mark.
pub fn preface(saved: &Saved, label: &str) -> Vec<u8> {
    let mut out = sanitize(&saved.bytes);
    out.extend_from_slice(MODE_RESET.as_bytes());
    out.extend_from_slice(format!("\r\n\x1b[2m──── {label} ────\x1b[0m\r\n").as_bytes());
    out.extend_from_slice(RESTORE_MARK.as_bytes());
    out
}

fn encode(saved_at: u64, bytes: &[u8]) -> io::Result<Vec<u8>> {
    let mut plain = Vec::with_capacity(8 + bytes.len());
    plain.extend_from_slice(&saved_at.to_le_bytes());
    plain.extend_from_slice(bytes);
    let sealed = protect(&plain, ENTROPY);
    plain.fill(0);
    let sealed = sealed?;
    let mut file = Vec::with_capacity(MAGIC.len() + sealed.len());
    file.extend_from_slice(MAGIC);
    file.extend_from_slice(&sealed);
    Ok(file)
}

fn decode(file: &[u8]) -> io::Result<Saved> {
    let sealed = file
        .strip_prefix(MAGIC.as_slice())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not a saved output file"))?;
    let mut plain = unprotect(sealed, ENTROPY)?;
    if plain.len() < 8 || plain.len() > 8 + PER_SESSION {
        plain.fill(0);
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "saved output has the wrong size",
        ));
    }
    let mut stamp = [0u8; 8];
    stamp.copy_from_slice(&plain[..8]);
    let bytes = plain[8..].to_vec();
    plain.fill(0);
    Ok(Saved {
        saved_at: u64::from_le_bytes(stamp),
        bytes,
    })
}

#[cfg(windows)]
fn protect(data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let input = blob(data)?;
    let entropy = blob(entropy)?;
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: the input blobs point at live slices that DPAPI only reads, and
    // `output` is written by the call and freed by `take_blob`.
    let ok = unsafe {
        CryptProtectData(
            &input,
            std::ptr::null(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(take_blob(output))
}

#[cfg(windows)]
fn unprotect(data: &[u8], entropy: &[u8]) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let input = blob(data)?;
    let entropy = blob(entropy)?;
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // SAFETY: as in `protect`.
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            std::ptr::null_mut(),
            &entropy,
            std::ptr::null(),
            std::ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(take_blob(output))
}

/// A read-only view of `data` for DPAPI.
#[cfg(windows)]
fn blob(data: &[u8]) -> io::Result<windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB> {
    Ok(
        windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(data.len()).map_err(io::Error::other)?,
            pbData: data.as_ptr().cast_mut(),
        },
    )
}

/// Copies a blob DPAPI allocated, wipes it and frees it.
#[cfg(windows)]
fn take_blob(blob: windows_sys::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB) -> Vec<u8> {
    use windows_sys::Win32::Foundation::LocalFree;
    if blob.pbData.is_null() {
        return Vec::new();
    }
    // SAFETY: DPAPI returned `cbData` bytes at `pbData`, which stay valid until
    // the LocalFree below.
    let data = unsafe { std::slice::from_raw_parts_mut(blob.pbData, blob.cbData as usize) };
    let copy = data.to_vec();
    data.fill(0);
    // SAFETY: DPAPI allocates its output with LocalAlloc.
    unsafe { LocalFree(blob.pbData.cast()) };
    copy
}

#[cfg(not(windows))]
fn protect(_: &[u8], _: &[u8]) -> io::Result<Vec<u8>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "saved output needs DPAPI",
    ))
}

#[cfg(not(windows))]
fn unprotect(_: &[u8], _: &[u8]) -> io::Result<Vec<u8>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "saved output needs DPAPI",
    ))
}

/// `at` (Unix seconds) as local `YYYY-MM-DD HH:MM`.
pub fn local_time(at: u64) -> String {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{
            Foundation::{FILETIME, SYSTEMTIME},
            System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
        };
        let ticks = at.saturating_add(11_644_473_600).saturating_mul(10_000_000);
        let file_time = FILETIME {
            dwLowDateTime: ticks as u32,
            dwHighDateTime: (ticks >> 32) as u32,
        };
        // SAFETY: plain structs, written by the calls.
        let mut utc: SYSTEMTIME = unsafe { std::mem::zeroed() };
        let mut local: SYSTEMTIME = unsafe { std::mem::zeroed() };
        // SAFETY: valid pointers to the structs above.
        let ok = unsafe {
            FileTimeToSystemTime(&file_time, &mut utc) != 0
                && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) != 0
        };
        if ok {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute
            );
        }
    }
    format!("@{at}")
}

pub struct ScrollbackStore {
    dir: PathBuf,
    state: Mutex<State>,
}

struct State {
    /// Saving is on; turning it off deletes every file.
    enabled: bool,
    /// The sequence number each kept file was written at.
    written: HashMap<String, u64>,
}

impl ScrollbackStore {
    pub fn new(dir: PathBuf, enabled: bool) -> Self {
        Self {
            dir,
            state: Mutex::new(State {
                enabled,
                written: HashMap::new(),
            }),
        }
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        valid_id(id).then(|| self.dir.join(format!("{id}.bin")))
    }

    /// Turns saving on or off. Off deletes every saved file at once.
    pub fn set_enabled(&self, enabled: bool) {
        let mut state = self.state.lock();
        state.enabled = enabled;
        if !enabled {
            state.written.clear();
            remove_all(&self.dir);
        }
    }

    /// Deletes every saved file; saving goes on as before.
    pub fn clear(&self) {
        let mut state = self.state.lock();
        state.written.clear();
        remove_all(&self.dir);
    }

    /// Writes the sessions that fit (see [`select`]) and deletes every other
    /// file, so a closed tab's output doesn't stay behind.
    pub fn save(&self, candidates: Vec<Candidate>, now: u64) {
        let mut state = self.state.lock();
        if !state.enabled {
            return;
        }
        let kept: Vec<Candidate> = select(
            candidates
                .into_iter()
                .filter(|c| valid_id(&c.id) && !c.bytes.is_empty())
                .map(|mut c| {
                    let from = c.bytes.len() - tail(&c.bytes).len();
                    c.bytes.drain(..from);
                    c
                })
                .collect(),
        );
        if fs::create_dir_all(&self.dir).is_err() {
            tracing::warn!("the saved output folder could not be created");
            return;
        }
        let mut written = HashMap::new();
        for candidate in &kept {
            let Some(path) = self.path(&candidate.id) else {
                continue;
            };
            if state.written.get(&candidate.id) == Some(&candidate.seq) && path.exists() {
                written.insert(candidate.id.clone(), candidate.seq);
                continue;
            }
            match encode(now, &candidate.bytes).and_then(|data| write_replacing(&path, &data)) {
                Ok(()) => {
                    written.insert(candidate.id.clone(), candidate.seq);
                }
                Err(error) => {
                    let _ = fs::remove_file(&path);
                    tracing::warn!(os_error = error.raw_os_error(), "saved output not written");
                }
            }
        }
        for (id, path) in files(&self.dir) {
            if !written.contains_key(&id) {
                let _ = fs::remove_file(path);
            }
        }
        state.written = written;
    }

    /// The saved output of session `id`, which is deleted whether or not it
    /// could be read. A bad id, a missing file, a file of another user and a
    /// damaged one all give `None`.
    pub fn take(&self, id: &str) -> Option<Saved> {
        let path = self.path(id)?;
        let _state = self.state.lock();
        let data = fs::read(&path).ok()?;
        let _ = fs::remove_file(&path);
        match decode(&data) {
            Ok(saved) => Some(saved),
            Err(error) => {
                tracing::warn!(
                    os_error = error.raw_os_error(),
                    "saved output could not be read and was deleted"
                );
                None
            }
        }
    }
}

/// The saved files in `dir`, by session id.
fn files(dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name.strip_suffix(".bin").unwrap_or(&name).to_string();
            Some((id, entry.path()))
        })
        .collect()
}

/// Deletes every file in the folder, temporary and unknown ones included.
fn remove_all(dir: &Path) {
    for (_, path) in files(dir) {
        if path.is_file() {
            let _ = fs::remove_file(path);
        }
    }
}

/// Writes through a temporary file and a rename, so a crash leaves the old file.
fn write_replacing(path: &Path, data: &[u8]) -> io::Result<()> {
    let temp = path.with_extension("bin.tmp");
    fs::write(&temp, data)?;
    fs::rename(&temp, path)
}

#[cfg(test)]
mod tests;
