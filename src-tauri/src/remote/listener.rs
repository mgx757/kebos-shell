//! The TCP and TLS side of the phone link. It reads frames, gives each to the
//! connection's state machine and writes what comes back. It exists only while
//! [`serve`] runs, and the app runs it only while "Phone access" is on, so with
//! the setting off there is no socket at all (threat model 3c).
use super::{
    identity::Identity,
    protocol::{decode, encode},
    session::{Connection, Host, Step},
};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, Ipv4Addr},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
    task::JoinSet,
    time::{interval, timeout},
};
use tokio_rustls::TlsAcceptor;

/// How long a phone may take to read what it is sent. One that stopped reading
/// would otherwise hold its connection, and what it may do, for good.
const WRITE_WAIT: Duration = Duration::from_secs(10);

/// What a listener allows from strangers.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Connections that haven't authenticated yet, all together.
    pub unauthenticated: usize,
    /// Failures from one address before it is blocked.
    pub failures: u8,
    /// How long it stays blocked.
    pub block_for: Duration,
    /// TLS handshake, at most.
    pub tls_handshake: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            unauthenticated: 4,
            failures: 3,
            block_for: Duration::from_secs(10 * 60),
            tls_handshake: Duration::from_secs(5),
        }
    }
}

/// Whether an address may connect at all: this machine, a private network, a
/// link-local address, or the 100.64.0.0/10 range VPNs such as Tailscale use.
pub fn allowed_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => allowed_v4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => allowed_v4(v4),
            None => {
                let first = v6.segments()[0];
                v6.is_loopback() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80
            }
        },
    }
}

fn allowed_v4(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || (a == 100 && (64..=127).contains(&b))
}

/// Addresses that failed too often.
#[derive(Default)]
struct Blocklist {
    seen: HashMap<IpAddr, (u8, Option<Instant>)>,
}

impl Blocklist {
    fn blocked(&mut self, ip: IpAddr, now: Instant) -> bool {
        match self.seen.get(&ip) {
            Some((_, Some(until))) if now < *until => true,
            Some((_, Some(_))) => {
                self.seen.remove(&ip);
                false
            }
            _ => false,
        }
    }

    fn failed(&mut self, ip: IpAddr, now: Instant, limits: &Limits) {
        // The table can't grow without bound: a scan from many addresses
        // drops the oldest entries that aren't blocks.
        if self.seen.len() >= 1024 {
            self.seen
                .retain(|_, (_, until)| until.is_some_and(|u| now < u));
        }
        let entry = self.seen.entry(ip).or_insert((0, None));
        entry.0 = entry.0.saturating_add(1);
        if entry.0 >= limits.failures {
            entry.1 = Some(now + limits.block_for);
        }
    }

    /// A known phone authenticated from `ip`: its earlier failures don't count.
    fn succeeded(&mut self, ip: IpAddr) {
        self.seen.remove(&ip);
    }
}

/// Whether the peer only went away. A phone that tries several addresses drops
/// the slower attempts, often in the middle of the TLS handshake.
fn went_away(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof
            | io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
    )
}

struct Shared {
    blocklist: Mutex<Blocklist>,
    identity: Identity,
    limits: Limits,
    app_version: String,
    unauthenticated: AtomicUsize,
    started: Instant,
}

/// A connection that hasn't authenticated yet, counted by the accept loop. The
/// count goes down when it authenticates or ends, whichever comes first.
struct Slot<'a> {
    count: &'a AtomicUsize,
    held: bool,
}

impl Slot<'_> {
    fn release(&mut self) {
        if self.held {
            self.held = false;
            self.count.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.release();
    }
}

fn random<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    for chunk in out.chunks_mut(16) {
        let bytes = uuid::Uuid::new_v4().into_bytes();
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
    out
}

/// Serves phones on `listener` until `stop` becomes `true` (or its sender is
/// dropped). Ending it closes the socket and every connection. Each connection
/// gets its own clone of `host`, so one phone's slow request holds up no other.
pub async fn serve<H: Host + Clone + Send + 'static>(
    listener: TcpListener,
    identity: Identity,
    host: H,
    app_version: &str,
    limits: Limits,
    mut stop: watch::Receiver<bool>,
) -> Option<()> {
    let acceptor = TlsAcceptor::from(identity.server_config()?);
    let shared = Arc::new(Shared {
        blocklist: Mutex::new(Blocklist::default()),
        identity,
        limits,
        app_version: app_version.to_owned(),
        unauthenticated: AtomicUsize::new(0),
        started: Instant::now(),
    });
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            accepted = listener.accept() => {
                let Ok((stream, peer)) = accepted else { continue };
                let ip = peer.ip();
                let refused = !allowed_peer(ip)
                    || shared.blocklist.lock().blocked(ip, Instant::now())
                    || shared.unauthenticated.load(Ordering::SeqCst) >= shared.limits.unauthenticated;
                if refused {
                    drop(stream);
                    continue;
                }
                shared.unauthenticated.fetch_add(1, Ordering::SeqCst);
                tasks.spawn(connection(
                    stream,
                    ip,
                    acceptor.clone(),
                    shared.clone(),
                    host.clone(),
                ));
                // Finished connections don't pile up.
                while tasks.try_join_next().is_some() {}
            }
        }
    }
    drop(listener);
    tasks.abort_all();
    Some(())
}

fn milliseconds(shared: &Shared) -> u64 {
    u64::try_from(shared.started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

async fn connection<H: Host + Send + 'static>(
    stream: TcpStream,
    ip: IpAddr,
    acceptor: TlsAcceptor,
    shared: Arc<Shared>,
    mut host: H,
) {
    let mut slot = Slot {
        count: &shared.unauthenticated,
        held: true,
    };
    let fail = |shared: &Shared| {
        shared
            .blocklist
            .lock()
            .failed(ip, Instant::now(), &shared.limits);
    };
    let tls = match timeout(shared.limits.tls_handshake, acceptor.accept(stream)).await {
        Ok(Ok(tls)) => tls,
        Ok(Err(error)) if went_away(&error) => return,
        _ => {
            fail(&shared);
            return;
        }
    };
    let (mut reader, mut writer) = tokio::io::split(tls);
    let mut conn = Connection::new(
        milliseconds(&shared),
        shared.identity.sha256(),
        &shared.app_version,
        random::<16>(),
        random::<32>(),
    );
    let mut buffer: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut ticker = interval(Duration::from_millis(250));
    let mut pump = interval(Duration::from_millis(40));
    let (mut version, mut pushed) = (host.snapshot_version(), 0u64);
    loop {
        // Everything already read, one frame at a time.
        loop {
            let step = match decode(&buffer, conn.frame_limit()) {
                Ok(None) => break,
                Ok(Some((parsed, used))) => {
                    buffer.drain(..used);
                    let now = milliseconds(&shared);
                    // Stopping a project or opening a terminal can take
                    // seconds, so it never runs on the async threads.
                    let work = tokio::task::spawn_blocking(move || {
                        let step = conn.on_parsed(now, parsed, &mut host);
                        (conn, host, step)
                    });
                    let Ok((back, kept, step)) = work.await else {
                        return;
                    };
                    (conn, host) = (back, kept);
                    step
                }
                Err(_) => conn.on_bad_frame(),
            };
            if !finish(&mut writer, step, &shared, &fail).await {
                return;
            }
            if slot.held && conn.device_id().is_some() {
                slot.release();
                shared.blocklist.lock().succeeded(ip);
            }
        }
        tokio::select! {
            read = reader.read(&mut chunk) => match read {
                Ok(0) | Err(_) => return,
                Ok(n) => buffer.extend_from_slice(&chunk[..n]),
            },
            _ = pump.tick(), if conn.is_watching() => {
                let step = conn.pump(&mut host);
                if !finish(&mut writer, step, &shared, &fail).await {
                    return;
                }
            }
            _ = ticker.tick() => {
                let now = milliseconds(&shared);
                let mut step = conn.tick(now, &mut host);
                if !step.close {
                    let latest = host.snapshot_version();
                    if latest != version && now.saturating_sub(pushed) >= 1000 {
                        version = latest;
                        pushed = now;
                        step.send.extend(conn.snapshot(&host).send);
                    }
                }
                if !finish(&mut writer, step, &shared, &fail).await {
                    return;
                }
            }
        }
    }
}

/// Sends what the step says and applies its verdict. `false` when the
/// connection is over.
async fn finish(
    writer: &mut (impl AsyncWriteExt + Unpin),
    step: Step,
    shared: &Shared,
    fail: &impl Fn(&Shared),
) -> bool {
    if step.failure {
        fail(shared);
    }
    let sent = timeout(WRITE_WAIT, async {
        for message in &step.send {
            let Ok(frame) = encode(message) else { continue };
            if writer.write_all(&frame).await.is_err() {
                return false;
            }
        }
        let flushed = writer.flush().await.is_ok();
        if step.close {
            let _ = writer.shutdown().await;
        }
        flushed && !step.close
    });
    sent.await.unwrap_or(false)
}

#[cfg(test)]
mod tests;
