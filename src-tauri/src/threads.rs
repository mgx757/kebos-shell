//! Background threads that cannot take the app down. A panic is caught, logged,
//! and handed to the caller's recovery code; the rest of the app keeps running.
use std::{
    any::Any,
    io,
    panic::{self, AssertUnwindSafe},
    thread,
};

fn panic_text(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).into()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "unknown panic".into()
    }
}

/// Runs `body` and reports a panic instead of unwinding further. `what` names the
/// work in the report; it must never contain user data.
pub fn catch(what: &str, body: impl FnOnce()) -> Result<(), String> {
    panic::catch_unwind(AssertUnwindSafe(body)).map_err(|payload| {
        let text = panic_text(payload.as_ref());
        report(what, &text);
        text
    })
}

/// Starts a named thread whose panic is caught and reported.
pub fn spawn(name: &str, body: impl FnOnce() + Send + 'static) -> io::Result<()> {
    spawn_with(name, body, |_| {})
}

/// Like [`spawn`], then runs `recover` on the same thread after a panic.
pub fn spawn_with(
    name: &str,
    body: impl FnOnce() + Send + 'static,
    recover: impl FnOnce(&str) + Send + 'static,
) -> io::Result<()> {
    let what = name.to_string();
    thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            if let Err(text) = catch(&what, body) {
                recover(&text);
            }
        })
        .map(|_| ())
}

fn report(what: &str, text: &str) {
    eprintln!("OLUZA Shell: caught a panic in {what}: {text}");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_panicking_thread_runs_its_recovery_and_nothing_else_fails() {
        let (tx, rx) = mpsc::channel();
        spawn_with(
            "oluza-test-panic",
            || panic!("forced for a test"),
            move |text| tx.send(text.to_string()).unwrap(),
        )
        .unwrap();
        let text = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert_eq!(text, "forced for a test");
        assert!(catch("ok", || {}).is_ok());
    }
}
