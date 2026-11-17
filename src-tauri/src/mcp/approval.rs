//! The user's approval of an agent's action. One request is shown at a time;
//! the others wait their turn. No answer within [`ANSWER_WAIT`] is a denial,
//! and so is closing the pipe, turning actions off or "Disconnect agents".
use parking_lot::{Condvar, Mutex};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

/// How long the user has to answer once the request is shown.
pub const ANSWER_WAIT: Duration = Duration::from_secs(60);
/// How long a request may wait behind others before it gives up.
pub const QUEUE_WAIT: Duration = Duration::from_secs(300);
/// Requests that may wait behind the one on screen. More are refused at once,
/// so many bridges can't hold the queue and bury the user in dialogs.
pub const MAX_WAITING: usize = 3;

/// What the dialog shows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompt {
    pub id: u64,
    /// The tab the agent runs in, or `None` when it runs outside the app.
    pub tab: Option<String>,
    pub tool: String,
    /// What the action works on: a tab, a project or a port.
    pub target: String,
    /// The exact command, or what the action does, in full.
    pub detail: String,
    /// Unix milliseconds by which the request is denied.
    pub deadline: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Allowed,
    Denied,
    TimedOut,
    /// The pipe closed, actions were turned off, or agents were disconnected.
    Cancelled,
    /// [`MAX_WAITING`] requests already wait; this one was never queued.
    QueueFull,
}

/// Shows a prompt, or hides the dialog (`None`).
pub type Show = Box<dyn Fn(Option<&Prompt>) + Send + Sync>;

/// What an agent asks to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub tab: Option<String>,
    pub tool: String,
    pub target: String,
    pub detail: String,
}

#[derive(Default)]
struct State {
    next: u64,
    /// Ids in the order they asked.
    queue: VecDeque<u64>,
    waiting: HashMap<u64, Request>,
    open: Option<(Prompt, Instant)>,
    answers: HashMap<u64, Decision>,
    /// The pipe is closing: anything asked now is cancelled at once.
    closed: bool,
}

pub struct Approvals {
    state: Mutex<State>,
    changed: Condvar,
    show: Mutex<Option<Show>>,
    answer_wait: Duration,
    queue_wait: Duration,
}

impl Default for Approvals {
    fn default() -> Self {
        Self::with_waits(ANSWER_WAIT, QUEUE_WAIT)
    }
}

fn unix_millis_after(wait: Duration) -> u64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    u64::try_from((now + wait).as_millis()).unwrap_or(u64::MAX)
}

impl Approvals {
    pub fn with_waits(answer_wait: Duration, queue_wait: Duration) -> Self {
        Self {
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
            show: Mutex::new(None),
            answer_wait,
            queue_wait,
        }
    }

    /// Where prompts go: the window, and a notification when it isn't focused.
    pub fn attach(&self, show: Show) {
        *self.show.lock() = Some(show);
    }

    /// Called with the state locked, so the window sees changes in order.
    fn tell(&self, prompt: Option<&Prompt>) {
        if let Some(show) = self.show.lock().as_ref() {
            show(prompt);
        }
    }

    /// The prompt on screen, for a window that loads while one is open.
    pub fn current(&self) -> Option<Prompt> {
        self.state.lock().open.as_ref().map(|(p, _)| p.clone())
    }

    /// Asks the user and blocks until they answer, the request times out, or it
    /// is cancelled. Nothing is shown when no window is attached: denied.
    pub fn ask(&self, request: Request) -> Decision {
        if self.show.lock().is_none() {
            return Decision::Denied;
        }
        let mut state = self.state.lock();
        if state.closed {
            return Decision::Cancelled;
        }
        // `waiting` holds the requests not yet shown.
        if state.waiting.len() >= MAX_WAITING {
            return Decision::QueueFull;
        }
        state.next += 1;
        let id = state.next;
        state.queue.push_back(id);
        state.waiting.insert(id, request);
        let asked = Instant::now();
        loop {
            if let Some(decision) = state.answers.remove(&id) {
                return decision;
            }
            let mine = state.open.as_ref().is_some_and(|(p, _)| p.id == id);
            if !mine && state.open.is_none() && state.queue.front() == Some(&id) {
                if let Some(waiting) = state.waiting.remove(&id) {
                    let prompt = Prompt {
                        id,
                        tab: waiting.tab,
                        tool: waiting.tool,
                        target: waiting.target,
                        detail: waiting.detail,
                        deadline: unix_millis_after(self.answer_wait),
                    };
                    self.tell(Some(&prompt));
                    state.open = Some((prompt, Instant::now()));
                }
                continue;
            }
            let deadline = match &state.open {
                Some((p, opened)) if p.id == id => *opened + self.answer_wait,
                _ => asked + self.queue_wait,
            };
            if Instant::now() >= deadline {
                state.queue.retain(|q| *q != id);
                state.waiting.remove(&id);
                if mine {
                    state.open = None;
                    self.tell(None);
                }
                self.changed.notify_all();
                return Decision::TimedOut;
            }
            self.changed.wait_until(&mut state, deadline);
        }
    }

    /// The user's answer to the prompt on screen. An answer to anything else
    /// (a prompt that already timed out) is ignored.
    pub fn answer(&self, id: u64, allow: bool) -> bool {
        let mut state = self.state.lock();
        if !state.open.as_ref().is_some_and(|(p, _)| p.id == id) {
            return false;
        }
        state.open = None;
        state.queue.retain(|q| *q != id);
        let decision = if allow {
            Decision::Allowed
        } else {
            Decision::Denied
        };
        state.answers.insert(id, decision);
        self.tell(None);
        self.changed.notify_all();
        true
    }

    /// Takes requests again after [`Self::cancel_all`].
    pub fn reopen(&self) {
        self.state.lock().closed = false;
    }

    /// Denies everything shown or waiting, and anything asked until
    /// [`Self::reopen`].
    pub fn cancel_all(&self) {
        let mut state = self.state.lock();
        state.closed = true;
        let ids: Vec<u64> = state.queue.drain(..).collect();
        for id in ids {
            state.answers.insert(id, Decision::Cancelled);
        }
        state.waiting.clear();
        if state.open.take().is_some() {
            self.tell(None);
        }
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    /// Every prompt shown, and `None` for every time the dialog closed.
    type Shown = Arc<Mutex<Vec<Option<Prompt>>>>;

    fn approvals(answer_ms: u64) -> (Arc<Approvals>, Shown) {
        let approvals = Arc::new(Approvals::with_waits(
            Duration::from_millis(answer_ms),
            Duration::from_secs(30),
        ));
        let shown = Arc::new(Mutex::new(Vec::new()));
        let log = shown.clone();
        approvals.attach(Box::new(move |prompt| log.lock().push(prompt.cloned())));
        (approvals, shown)
    }

    fn request(tool: &str, detail: &str) -> Request {
        Request {
            tab: Some("tab".into()),
            tool: tool.into(),
            target: "target".into(),
            detail: detail.into(),
        }
    }

    fn wait_for(what: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !what() {
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn no_answer_in_time_is_a_denial_and_the_dialog_closes() {
        let (approvals, shown) = approvals(100);
        let started = Instant::now();
        let decision = approvals.ask(request("run_command", "echo hi"));
        assert_eq!(decision, Decision::TimedOut);
        assert!(started.elapsed() >= Duration::from_millis(100));
        let shown = shown.lock();
        assert_eq!(shown.len(), 2);
        assert_eq!(
            shown[0].as_ref().map(|p| p.detail.as_str()),
            Some("echo hi")
        );
        assert_eq!(shown[1], None);
        assert_eq!(approvals.current(), None);
    }

    #[test]
    fn the_default_wait_is_sixty_seconds() {
        assert_eq!(ANSWER_WAIT, Duration::from_secs(60));
    }

    #[test]
    fn without_a_window_nothing_is_asked_and_the_answer_is_no() {
        let approvals = Approvals::default();
        assert_eq!(
            approvals.ask(request("run_command", "dir")),
            Decision::Denied
        );
    }

    #[test]
    fn one_prompt_at_a_time_and_the_next_waits_its_turn() {
        let (approvals, _) = approvals(10_000);
        let done = Arc::new(AtomicUsize::new(0));
        let ask = |detail: &'static str| {
            let (approvals, done) = (approvals.clone(), done.clone());
            std::thread::spawn(move || {
                let decision = approvals.ask(request("run_command", detail));
                done.fetch_add(1, Ordering::SeqCst);
                decision
            })
        };
        let first = ask("first");
        wait_for(|| approvals.current().is_some());
        let second = ask("second");
        std::thread::sleep(Duration::from_millis(50));
        // The second is not shown while the first is open.
        let open = approvals.current().unwrap();
        assert_eq!(open.detail, "first");
        assert_eq!(done.load(Ordering::SeqCst), 0);
        // A stale or wrong id changes nothing.
        assert!(!approvals.answer(open.id + 1, true));
        assert!(approvals.answer(open.id, false));
        assert_eq!(first.join().unwrap(), Decision::Denied);
        wait_for(|| approvals.current().is_some_and(|p| p.detail == "second"));
        let open = approvals.current().unwrap();
        assert!(approvals.answer(open.id, true));
        assert_eq!(second.join().unwrap(), Decision::Allowed);
        // Answered once only.
        assert!(!approvals.answer(open.id, true));
    }

    #[test]
    fn at_most_three_wait_behind_the_open_one_and_the_rest_are_refused_at_once() {
        let (approvals, shown) = approvals(10_000);
        let ask = || {
            let approvals = approvals.clone();
            std::thread::spawn(move || approvals.ask(request("run_command", "dir")))
        };
        let open = ask();
        wait_for(|| approvals.current().is_some());
        let waiting: Vec<_> = (0..MAX_WAITING).map(|_| ask()).collect();
        wait_for(|| approvals.state.lock().waiting.len() == MAX_WAITING);
        // The fourth waiting request is refused without a dialog or a wait.
        let started = Instant::now();
        assert_eq!(
            approvals.ask(request("run_command", "dir")),
            Decision::QueueFull
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(shown.lock().len(), 1);
        // Once one moves up to the dialog, there is room again.
        let first = approvals.current().unwrap();
        assert!(approvals.answer(first.id, false));
        assert_eq!(open.join().unwrap(), Decision::Denied);
        wait_for(|| approvals.state.lock().waiting.len() == MAX_WAITING - 1);
        let late = ask();
        wait_for(|| approvals.state.lock().waiting.len() == MAX_WAITING);
        approvals.cancel_all();
        for handle in waiting.into_iter().chain([late]) {
            assert_eq!(handle.join().unwrap(), Decision::Cancelled);
        }
    }

    #[test]
    fn cancelling_denies_what_is_open_and_what_waits() {
        let (approvals, _) = approvals(10_000);
        let ask = || {
            let approvals = approvals.clone();
            std::thread::spawn(move || approvals.ask(request("free_port", "port 3000")))
        };
        let first = ask();
        wait_for(|| approvals.current().is_some());
        let second = ask();
        std::thread::sleep(Duration::from_millis(30));
        approvals.cancel_all();
        assert_eq!(first.join().unwrap(), Decision::Cancelled);
        assert_eq!(second.join().unwrap(), Decision::Cancelled);
        assert_eq!(approvals.current(), None);
        // Closed until reopened: a late call can't put a dialog up.
        assert_eq!(
            approvals.ask(request("run_command", "dir")),
            Decision::Cancelled
        );
        approvals.reopen();
        let late = ask();
        wait_for(|| approvals.current().is_some());
        approvals.cancel_all();
        assert_eq!(late.join().unwrap(), Decision::Cancelled);
    }
}
