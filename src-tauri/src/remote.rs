//! Access from the phone (iShell). `protocol` is the wire format; `session`
//! decides what each message means; `pairing` and `devices` hold who may
//! connect; `identity` and `listener` carry it over TLS. None of it knows the
//! rest of the app: the app hands `listener::serve` a [`session::Host`]. See
//! section 3c of the threat model and `docs/protocol/v1.md`.
pub mod devices;
pub mod identity;
pub mod listener;
pub mod pairing;
pub mod protocol;
pub mod session;
