//! Pairing a new phone (threat model 3c, decision 2). The user opens it on the
//! PC, which shows a QR code holding a one-time token. The phone proves it holds
//! the key it offers and the PC shows the phone's name and a short code; the
//! phone is added only when the user presses Allow on the PC.
//!
//! This holds the state and the rules. The caller supplies the clock and the
//! random values, so every rule can be tested without waiting.
use std::time::Duration;

/// How long the QR code works, and how long the user has to press Allow.
pub const LIFETIME: Duration = Duration::from_secs(120);
/// Wrong tokens tried before the pairing closes by itself.
pub const MAX_WRONG_TOKENS: u8 = 5;

/// What the user is asked on the PC.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub name: String,
    pub code: String,
}

/// A phone the user allowed. The caller adds it to the device list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Allowed {
    pub device_id: String,
    pub name: String,
    pub public_key: Vec<u8>,
}

/// What the phone's connection finds out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Still waiting for the user.
    Waiting,
    /// The user allowed it; this is the new device's id.
    Allowed(String),
    /// Refused, expired or replaced.
    Refused,
}

/// No pairing is open, the token is wrong or used, or the time is up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Refused;

struct Open {
    token: String,
    until: u64,
    wrong: u8,
}

struct Pending {
    ticket: u64,
    request: Request,
    device_id: String,
    public_key: Vec<u8>,
    until: u64,
    decision: Option<bool>,
}

#[derive(Default)]
pub struct Pairing {
    open: Option<Open>,
    pending: Option<Pending>,
    next_ticket: u64,
}

/// Equal without stopping at the first difference.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

impl Pairing {
    /// Starts a pairing with `token` (random, 16 to 64 letters, digits, `-`
    /// or `_`) for [`LIFETIME`] from `now` (Unix seconds). Replaces an open one
    /// and cancels a phone that was waiting.
    pub fn open(&mut self, now: u64, token: String) {
        self.pending = None;
        self.open = Some(Open {
            token,
            until: now + LIFETIME.as_secs(),
            wrong: 0,
        });
    }

    pub fn close(&mut self) {
        self.open = None;
        self.pending = None;
    }

    /// Whether a QR code is showing, and until when.
    pub fn is_open(&self, now: u64) -> Option<u64> {
        self.open
            .as_ref()
            .filter(|o| now < o.until)
            .map(|o| o.until)
    }

    /// A phone presents the token. The token works once: it is spent whether or
    /// not the user then allows the phone. On success, returns the ticket the
    /// phone's connection polls with.
    pub fn offer(
        &mut self,
        now: u64,
        token: &str,
        device_id: &str,
        public_key: &[u8],
        name: &str,
        code: String,
    ) -> Result<u64, Refused> {
        let Some(open) = self.open.as_mut().filter(|o| now < o.until) else {
            self.open = None;
            return Err(Refused);
        };
        if !same(&open.token, token) {
            open.wrong += 1;
            if open.wrong >= MAX_WRONG_TOKENS {
                self.close();
            }
            return Err(Refused);
        }
        self.open = None;
        self.next_ticket += 1;
        self.pending = Some(Pending {
            ticket: self.next_ticket,
            request: Request {
                name: name.to_owned(),
                code,
            },
            device_id: device_id.to_owned(),
            public_key: public_key.to_vec(),
            until: now + LIFETIME.as_secs(),
            decision: None,
        });
        Ok(self.next_ticket)
    }

    /// What the user is asked, if a phone is waiting.
    pub fn request(&self, now: u64) -> Option<&Request> {
        self.pending
            .as_ref()
            .filter(|p| now < p.until && p.decision.is_none())
            .map(|p| &p.request)
    }

    /// The user pressed Allow. The phone to add, once.
    pub fn allow(&mut self, now: u64) -> Option<Allowed> {
        let pending = self
            .pending
            .as_mut()
            .filter(|p| now < p.until && p.decision.is_none())?;
        pending.decision = Some(true);
        Some(Allowed {
            device_id: pending.device_id.clone(),
            name: pending.request.name.clone(),
            public_key: pending.public_key.clone(),
        })
    }

    /// The user pressed Deny.
    pub fn deny(&mut self) {
        if let Some(pending) = self.pending.as_mut().filter(|p| p.decision.is_none()) {
            pending.decision = Some(false);
        }
    }

    /// What became of `ticket`. Once `Allowed` or `Refused` has been read, the
    /// phone is no longer remembered.
    pub fn outcome(&mut self, now: u64, ticket: u64) -> Outcome {
        let Some(pending) = self.pending.as_ref().filter(|p| p.ticket == ticket) else {
            return Outcome::Refused;
        };
        let outcome = match pending.decision {
            Some(true) => Outcome::Allowed(pending.device_id.clone()),
            Some(false) => Outcome::Refused,
            None if now >= pending.until => Outcome::Refused,
            None => Outcome::Waiting,
        };
        if outcome != Outcome::Waiting {
            self.pending = None;
        }
        outcome
    }
}

#[cfg(test)]
mod tests;
