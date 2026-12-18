//! Access from the phone (iShell). `protocol` is the wire format; `session`
//! decides what each message means; `pairing` and `devices` hold who may
//! connect; `identity` and `listener` carry it over TLS; `phone` ties them
//! together for the app. None of it knows the rest of the app: the app hands
//! `phone::Phone` a [`phone::Snapshots`] and a [`phone::Seal`]. See section 3c
//! of the threat model and `docs/protocol/v1.md`.
pub mod devices;
pub mod identity;
pub mod listener;
pub mod pairing;
pub mod phone;
pub mod protocol;
pub mod session;
#[cfg(test)]
mod testing;
