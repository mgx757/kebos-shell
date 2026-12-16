//! Access from the phone (iShell). Only the wire protocol exists so far; the
//! listener, pairing and device list come later. See section 3c of the threat
//! model and `docs/protocol/v1.md`.
pub mod devices;
pub mod pairing;
pub mod protocol;
pub mod session;
