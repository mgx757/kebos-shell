//! The user's approval of an agent's action. One request is shown at a time;
//! the others wait their turn. No answer within [`ANSWER_WAIT`] is a denial,
//! and so is the agent closing its pipe, turning actions off or "Disconnect
//! agents". After a denial or a timeout the agent must wait (see [`PAUSES`])
//! before it may ask again.
//!
//! The user can also allow more than once: the same action of the same agent
//! on the same tab, project or port for [`GRANT_FOR`] (until the agent
//! disconnects or actions are turned off; for a command, that exact command
//! only), or one exact command in one folder for good ([`Rule`], kept in the settings and listed there).
use parking_lot::{Condvar, Mutex, MutexGuard};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    time::{Duration, Instant},
};

/// How long the user has to answer once the request is shown.
pub const ANSWER_WAIT: Duration = Duration::from_secs(60);
/// How long an agent's own question ([`Request::session`]) may be answered
/// here, and how long it may wait for its turn before that. It costs nothing
/// to let it stand: the agent waits in its tab either way.
pub const QUESTION_WAIT: Duration = Duration::from_secs(600);
/// How long a request may wait behind others before it gives up.
pub const QUEUE_WAIT: Duration = Duration::from_secs(300);
/// Requests that may wait behind the one on screen. More are refused at once,
/// so many bridges can't hold the queue and bury the user in dialogs.
pub const MAX_WAITING: usize = 3;
/// The same for agents' own questions, counted apart: neither kind can fill
/// the other's places. One agent of the board may have several at once.
pub const MAX_QUESTIONS: usize = 8;
/// How long an agent's actions are refused after its first, second, and third
/// or later denial or timeout in a row. An allowed request starts it over.
pub const PAUSES: [Duration; 3] = [
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(120),
];
/// Denials or timeouts in a row after which the agent's connection is closed.
pub const STRIKES_OUT: u32 = 3;
/// How long "Allow for 10 minutes" lasts.
pub const GRANT_FOR: Duration = Duration::from_secs(600);

/// A command the user always allows in one folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rule {
    pub command: String,
    pub folder: String,
}

/// Folders compare without case and trailing separators, as Windows does.
fn same_folder(a: &str, b: &str) -> bool {
    let trim = |s: &str| s.trim_end_matches(['\\', '/']).to_lowercase();
    trim(a) == trim(b)
}

impl Rule {
    /// Whether this rule allows `request` without asking.
    pub fn allows(&self, request: &Request) -> bool {
        request.tool == "run_command"
            && request.detail == self.command
            && request
                .folder
                .as_deref()
                .is_some_and(|f| same_folder(f, &self.folder))
    }
}

/// How the user allowed a request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remember {
    Once,
    /// The same action, agent and target for [`GRANT_FOR`]. A command must
    /// also be the same one, to the letter.
    TenMinutes,
    /// This exact command in this folder, for good.
    Always,
}

struct Grant {
    agent: u32,
    tool: String,
    scope: String,
    /// The exact command, when the grant is for one.
    command: Option<String>,
    until: Instant,
}

/// What a grant for `request` is limited to beyond its tool and scope.
fn command_of(request: &Request) -> Option<&str> {
    (request.tool == "run_command").then_some(request.detail.as_str())
}

impl Grant {
    fn allows(&self, request: &Request) -> bool {
        self.agent == request.agent
            && self.tool == request.tool
            && self.scope == request.scope
            && self.command.as_deref() == command_of(request)
    }
}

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
    /// The folder a command would run in, when "Always allow" is offered, or
    /// the one an agent's own question is about.
    pub folder: Option<String>,
    /// The agent's tab, when this is its own question: it can be answered
    /// there too, and only once, never for a while or for good.
    pub session: Option<String>,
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
    /// The agent's last request was denied or timed out; it may ask again in
    /// this many seconds. Nothing was shown.
    Paused {
        seconds: u64,
    },
}

/// Shows a prompt, or hides the dialog (`None`).
pub type Show = Box<dyn Fn(Option<&Prompt>) + Send + Sync>;

/// What an agent asks to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// The process ID of the agent's bridge.
    pub agent: u32,
    pub tab: Option<String>,
    pub tool: String,
    pub target: String,
    pub detail: String,
    /// What a 10-minute grant covers: a session id, a project or a port.
    pub scope: String,
    /// The local folder a command runs in; "Always allow" needs one.
    pub folder: Option<String>,
    /// Set for what Claude Code or Codex asks by itself: the tab it would
    /// otherwise ask in. Without an answer here it asks there.
    pub session: Option<String>,
}

#[derive(Default)]
struct State {
    next: u64,
    /// Ids in the order they asked.
    queue: VecDeque<u64>,
    waiting: HashMap<u64, Request>,
    open: Option<(Prompt, Instant)>,
    answers: HashMap<u64, Decision>,
    /// The agent of every request shown or waiting.
    owners: HashMap<u64, u32>,
    /// Denials in a row, per agent.
    strikes: HashMap<u32, Strikes>,
    /// Agents whose pipe closed while a call ran: what they ask is cancelled.
    gone: HashSet<u32>,
    /// The pipe is closing: anything asked now is cancelled at once.
    closed: bool,
    /// The request behind the prompt on screen, for the grant it may leave.
    shown: Option<Request>,
    grants: Vec<Grant>,
    rules: Vec<Rule>,
    /// Agents whose last request was allowed by a grant or a rule.
    granted: HashSet<u32>,
}

struct Strikes {
    row: u32,
    /// Asked before this, the agent is refused without a dialog.
    until: Instant,
    /// Reached [`STRIKES_OUT`]; the server closes the connection.
    out: bool,
}

pub struct Approvals {
    state: Mutex<State>,
    changed: Condvar,
    show: Mutex<Option<Show>>,
    answer_wait: Duration,
    queue_wait: Duration,
    question_wait: Duration,
    pauses: [Duration; 3],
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
            question_wait: QUESTION_WAIT,
            pauses: PAUSES,
        }
    }

    /// Shorter pauses after a denial, for tests.
    #[cfg(test)]
    pub fn with_pauses(mut self, pauses: [Duration; 3]) -> Self {
        self.pauses = pauses;
        self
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
        let agent = request.agent;
        let mut state = self.state.lock();
        if state.closed || state.gone.contains(&agent) {
            return Decision::Cancelled;
        }
        // Allowed before, for a while or for good: not asked again.
        let now = Instant::now();
        state.grants.retain(|g| g.until > now);
        let granted = state.grants.iter().any(|g| g.allows(&request))
            || state.rules.iter().any(|r| r.allows(&request));
        if granted {
            state.strikes.remove(&agent);
            state.granted.insert(agent);
            return Decision::Allowed;
        }
        if let Some(strikes) = state.strikes.get(&agent) {
            let left = strikes.until.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                return Decision::Paused {
                    seconds: left.as_secs() + u64::from(left.subsec_nanos() > 0),
                };
            }
        }
        // `waiting` holds the requests not yet shown.
        let question = request.session.is_some();
        let alike = state
            .waiting
            .values()
            .filter(|w| w.session.is_some() == question)
            .count();
        if alike >= if question { MAX_QUESTIONS } else { MAX_WAITING } {
            return Decision::QueueFull;
        }
        state.next += 1;
        let id = state.next;
        state.queue.push_back(id);
        state.waiting.insert(id, request);
        state.owners.insert(id, agent);
        let decision = self.wait(&mut state, id, question);
        state.owners.remove(&id);
        match decision {
            // Each question comes from a process of its own that then ends.
            _ if question => {}
            Decision::Allowed => {
                state.strikes.remove(&agent);
            }
            Decision::Denied | Decision::TimedOut => {
                let strikes = state.strikes.entry(agent).or_insert(Strikes {
                    row: 0,
                    until: Instant::now(),
                    out: false,
                });
                strikes.row += 1;
                let step = usize::try_from(strikes.row - 1).unwrap_or(usize::MAX);
                let pause = self.pauses[step.min(self.pauses.len() - 1)];
                strikes.until = Instant::now() + pause;
                strikes.out |= strikes.row >= STRIKES_OUT;
            }
            _ => {}
        }
        decision
    }

    /// Waits for request `id`: shows it when its turn comes, then waits for
    /// the answer, the deadline or a cancel.
    fn wait(&self, state: &mut MutexGuard<'_, State>, id: u64, question: bool) -> Decision {
        let asked = Instant::now();
        let (answer_wait, queue_wait) = if question {
            (self.question_wait, self.question_wait)
        } else {
            (self.answer_wait, self.queue_wait)
        };
        loop {
            if let Some(decision) = state.answers.remove(&id) {
                return decision;
            }
            let mine = state.open.as_ref().is_some_and(|(p, _)| p.id == id);
            if !mine && state.open.is_none() && state.queue.front() == Some(&id) {
                if let Some(waiting) = state.waiting.remove(&id) {
                    let always = waiting.tool == "run_command" && waiting.folder.is_some();
                    let prompt = Prompt {
                        id,
                        tab: waiting.tab.clone(),
                        tool: waiting.tool.clone(),
                        target: waiting.target.clone(),
                        detail: waiting.detail.clone(),
                        deadline: unix_millis_after(answer_wait),
                        folder: if always || question {
                            waiting.folder.clone()
                        } else {
                            None
                        },
                        session: waiting.session.clone(),
                    };
                    state.shown = Some(waiting);
                    self.tell(Some(&prompt));
                    state.open = Some((prompt, Instant::now()));
                }
                continue;
            }
            let deadline = match &state.open {
                Some((p, opened)) if p.id == id => *opened + answer_wait,
                _ => asked + queue_wait,
            };
            if Instant::now() >= deadline {
                state.queue.retain(|q| *q != id);
                state.waiting.remove(&id);
                if mine {
                    state.open = None;
                    state.shown = None;
                    self.tell(None);
                }
                self.changed.notify_all();
                return Decision::TimedOut;
            }
            self.changed.wait_until(state, deadline);
        }
    }

    /// The agent's pipe closed while one of its calls ran: closes its dialog
    /// or drops it from the queue, and cancels anything it asks until
    /// [`Self::release_agent`].
    pub fn cancel_agent(&self, agent: u32) {
        let mut state = self.state.lock();
        state.gone.insert(agent);
        state.grants.retain(|g| g.agent != agent);
        let ids: Vec<u64> = state
            .owners
            .iter()
            .filter(|(_, owner)| **owner == agent)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.cancel(&mut state, id);
        }
        self.changed.notify_all();
    }

    /// The cancelled agent's call has ended; its process ID may connect again.
    pub fn release_agent(&self, agent: u32) {
        self.state.lock().gone.remove(&agent);
    }

    /// Whether the agent has just reached [`STRIKES_OUT`] denials in a row;
    /// true once per denial from then on.
    pub fn take_struck_out(&self, agent: u32) -> bool {
        self.state
            .lock()
            .strikes
            .get_mut(&agent)
            .is_some_and(|strikes| std::mem::take(&mut strikes.out))
    }

    /// Cancels one request, shown or waiting.
    fn cancel(&self, state: &mut State, id: u64) {
        state.queue.retain(|q| *q != id);
        state.waiting.remove(&id);
        if state.open.as_ref().is_some_and(|(p, _)| p.id == id) {
            state.open = None;
            state.shown = None;
            self.tell(None);
        }
        state.answers.insert(id, Decision::Cancelled);
    }

    /// Leaves the question on screen, if it is `id`, to the agent's own tab.
    pub fn hand_back(&self, id: u64) -> bool {
        let mut state = self.state.lock();
        let open = state
            .open
            .as_ref()
            .is_some_and(|(p, _)| p.id == id && p.session.is_some());
        if open {
            self.cancel(&mut state, id);
            self.changed.notify_all();
        }
        open
    }

    /// The user typed in the tab `session`: they answer its agent there, so
    /// its questions, shown or waiting, are over here.
    pub fn answered_in_tab(&self, session: &str) {
        let mut state = self.state.lock();
        let asks = |s: &Option<String>| s.as_deref() == Some(session);
        let mut ids: Vec<u64> = state
            .waiting
            .iter()
            .filter(|(_, request)| asks(&request.session))
            .map(|(id, _)| *id)
            .collect();
        ids.extend(
            state
                .open
                .as_ref()
                .filter(|(p, _)| asks(&p.session))
                .map(|(p, _)| p.id),
        );
        if ids.is_empty() {
            return;
        }
        for id in ids {
            self.cancel(&mut state, id);
        }
        self.changed.notify_all();
    }

    /// Whether the agent's last request was allowed without a dialog; true
    /// once, for the audit.
    pub fn take_granted(&self, agent: u32) -> bool {
        self.state.lock().granted.remove(&agent)
    }

    /// The rules the settings keep.
    pub fn set_rules(&self, rules: Vec<Rule>) {
        self.state.lock().rules = rules;
    }

    /// The user's answer to the prompt on screen. An answer to anything else
    /// (a prompt that already timed out) is ignored. Allowed with
    /// [`Remember::Always`], it returns the rule for the settings to keep.
    pub fn answer_remembering(
        &self,
        id: u64,
        allow: bool,
        remember: Remember,
    ) -> (bool, Option<Rule>) {
        let mut state = self.state.lock();
        if !state.open.as_ref().is_some_and(|(p, _)| p.id == id) {
            return (false, None);
        }
        let mut rule = None;
        if let (true, Some(request)) = (allow, state.shown.take()) {
            match remember {
                // Its own question is allowed once, whatever was asked for.
                _ if request.session.is_some() => {}
                Remember::Once => {}
                Remember::TenMinutes => state.grants.push(Grant {
                    agent: request.agent,
                    tool: request.tool.clone(),
                    scope: request.scope.clone(),
                    command: command_of(&request).map(str::to_owned),
                    until: Instant::now() + GRANT_FOR,
                }),
                Remember::Always => {
                    if let (true, Some(folder)) =
                        (request.tool == "run_command", request.folder.clone())
                    {
                        let new = Rule {
                            command: request.detail.clone(),
                            folder,
                        };
                        if !state.rules.contains(&new) {
                            state.rules.push(new.clone());
                        }
                        rule = Some(new);
                    }
                }
            }
        }
        (self.close_answered(&mut state, id, allow), rule)
    }

    /// The user's answer, allowing once.
    #[cfg(test)]
    pub fn answer(&self, id: u64, allow: bool) -> bool {
        self.answer_remembering(id, allow, Remember::Once).0
    }

    fn close_answered(&self, state: &mut MutexGuard<'_, State>, id: u64, allow: bool) -> bool {
        state.shown = None;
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

    /// Takes requests again after [`Self::cancel_all`], with every agent's
    /// pause lifted: the user turned agents off and on, or disconnected them.
    pub fn reopen(&self) {
        let mut state = self.state.lock();
        state.closed = false;
        state.strikes.clear();
    }

    /// Denies everything shown or waiting, and anything asked until
    /// [`Self::reopen`].
    pub fn cancel_all(&self) {
        let mut state = self.state.lock();
        state.closed = true;
        state.grants.clear();
        let ids: Vec<u64> = state.queue.drain(..).collect();
        for id in ids {
            state.answers.insert(id, Decision::Cancelled);
        }
        state.waiting.clear();
        state.shown = None;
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

    /// A request from a new agent each time, so no pause carries over.
    fn request(tool: &str, detail: &str) -> Request {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1000);
        Request {
            agent: NEXT.fetch_add(1, Ordering::SeqCst),
            tab: Some("tab".into()),
            tool: tool.into(),
            target: "target".into(),
            detail: detail.into(),
            ..Default::default()
        }
    }

    /// The id of the prompt on screen, once one is.
    fn wait_for_prompt(approvals: &Approvals) -> u64 {
        wait_for(|| approvals.current().is_some());
        approvals.current().map(|p| p.id).unwrap_or_default()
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

    fn from(agent: u32, detail: &str) -> Request {
        Request {
            agent,
            ..request("run_command", detail)
        }
    }

    #[test]
    fn an_agent_that_leaves_loses_its_dialog_and_its_place_in_the_queue() {
        let (approvals, shown) = approvals(10_000);
        let ask = |agent: u32, detail: &'static str| {
            let approvals = approvals.clone();
            std::thread::spawn(move || approvals.ask(from(agent, detail)))
        };
        let open = ask(1, "first");
        wait_for(|| approvals.current().is_some());
        let queued = ask(2, "second");
        let other = ask(3, "third");
        wait_for(|| approvals.state.lock().waiting.len() == 2);
        // Agent 2 leaves while it waits: it is dropped, the dialog stays.
        approvals.cancel_agent(2);
        assert_eq!(queued.join().unwrap(), Decision::Cancelled);
        assert_eq!(approvals.current().unwrap().detail, "first");
        // Agent 1 leaves while its dialog is open: the dialog closes and the
        // next one moves up.
        approvals.cancel_agent(1);
        assert_eq!(open.join().unwrap(), Decision::Cancelled);
        assert!(shown.lock().contains(&None));
        wait_for(|| approvals.current().is_some_and(|p| p.detail == "third"));
        // Until released, anything the gone agent asks is cancelled at once.
        assert_eq!(approvals.ask(from(1, "late")), Decision::Cancelled);
        approvals.release_agent(1);
        approvals.release_agent(2);
        let third = approvals.current().unwrap();
        assert!(approvals.answer(third.id, true));
        assert_eq!(other.join().unwrap(), Decision::Allowed);
        // A cancel is not a denial: no pause follows.
        let again = ask(1, "again");
        wait_for(|| approvals.current().is_some_and(|p| p.detail == "again"));
        approvals.cancel_all();
        assert_eq!(again.join().unwrap(), Decision::Cancelled);
    }

    #[test]
    fn after_a_denial_the_agent_waits_longer_each_time() {
        let pauses = [
            Duration::from_millis(200),
            Duration::from_millis(400),
            Duration::from_millis(800),
        ];
        let approvals = Arc::new(
            Approvals::with_waits(Duration::from_secs(10), Duration::from_secs(30))
                .with_pauses(pauses),
        );
        let shown = Arc::new(Mutex::new(0));
        let count = shown.clone();
        approvals.attach(Box::new(move |prompt| {
            if prompt.is_some() {
                *count.lock() += 1;
            }
        }));
        let deny = |agent: u32| {
            let asker = {
                let approvals = approvals.clone();
                std::thread::spawn(move || approvals.ask(from(agent, "dir")))
            };
            wait_for(|| approvals.current().is_some());
            let open = approvals.current().unwrap();
            assert!(approvals.answer(open.id, false));
            assert_eq!(asker.join().unwrap(), Decision::Denied);
        };
        for (strike, pause) in pauses.iter().enumerate() {
            let denied = Instant::now();
            deny(1);
            // Refused without a dialog until the pause is over.
            let before = *shown.lock();
            let Decision::Paused { seconds } = approvals.ask(from(1, "dir")) else {
                panic!("not paused after strike {strike}");
            };
            assert_eq!(seconds, 1);
            assert_eq!(*shown.lock(), before);
            // Only this agent is paused.
            assert_eq!(approvals.state.lock().strikes.len(), 1);
            assert_eq!(approvals.take_struck_out(1), strike == 2);
            while denied.elapsed() < *pause {
                assert!(matches!(
                    approvals.ask(from(1, "dir")),
                    Decision::Paused { .. }
                ));
                std::thread::sleep(Duration::from_millis(20));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // Once struck out, it is reported once per denial, not every call.
        assert!(!approvals.take_struck_out(1));
        // An allowed request starts the count over.
        let asker = {
            let approvals = approvals.clone();
            std::thread::spawn(move || approvals.ask(from(1, "dir")))
        };
        wait_for(|| approvals.current().is_some());
        assert!(approvals.answer(approvals.current().unwrap().id, true));
        assert_eq!(asker.join().unwrap(), Decision::Allowed);
        assert!(!approvals.state.lock().strikes.contains_key(&1));
        // A timeout counts as a denial.
        let quick = Approvals::with_waits(Duration::from_millis(30), Duration::from_secs(5))
            .with_pauses(pauses);
        quick.attach(Box::new(|_| {}));
        assert_eq!(quick.ask(from(1, "dir")), Decision::TimedOut);
        assert!(matches!(quick.ask(from(1, "dir")), Decision::Paused { .. }));
    }

    #[test]
    fn the_real_pauses_are_ten_seconds_thirty_seconds_and_two_minutes() {
        assert_eq!(PAUSES.map(|p| p.as_secs()), [10, 30, 120]);
        assert_eq!(STRIKES_OUT, 3);
    }

    #[test]
    fn ten_minutes_allows_the_same_action_on_the_same_target_without_asking() {
        let (approvals, shown) = approvals(5000);
        let ask_for = |approvals: &Arc<Approvals>, scope: &str, tool: &str, detail: &str| {
            let approvals = approvals.clone();
            let request = Request {
                agent: 9,
                tool: tool.into(),
                detail: detail.into(),
                scope: scope.into(),
                ..Default::default()
            };
            std::thread::spawn(move || approvals.ask(request))
        };
        let ask = |approvals: &Arc<Approvals>, scope: &str, tool: &str| {
            ask_for(approvals, scope, tool, "npm test")
        };
        let first = ask(&approvals, "tab-1", "run_command");
        let id = wait_for_prompt(&approvals);
        let (open, rule) = approvals.answer_remembering(id, true, Remember::TenMinutes);
        assert!(open && rule.is_none());
        assert_eq!(first.join().unwrap(), Decision::Allowed);
        let before = shown.lock().len();
        // Same agent, tool and tab: allowed at once, nothing shown.
        assert_eq!(
            ask(&approvals, "tab-1", "run_command").join().unwrap(),
            Decision::Allowed
        );
        assert_eq!(shown.lock().len(), before);
        // Another command in the same tab is asked again.
        let other = ask_for(&approvals, "tab-1", "run_command", "npm test & del x");
        let id = wait_for_prompt(&approvals);
        approvals.answer(id, true);
        assert_eq!(other.join().unwrap(), Decision::Allowed);
        // Another tab or another tool is asked again.
        let other = ask(&approvals, "tab-2", "run_command");
        let id = wait_for_prompt(&approvals);
        approvals.answer(id, false);
        assert_eq!(other.join().unwrap(), Decision::Denied);
        // Disconnecting ends the grant.
        approvals.cancel_all();
        approvals.reopen();
        let again = ask(&approvals, "tab-1", "run_command");
        let id = wait_for_prompt(&approvals);
        approvals.answer(id, false);
        assert_eq!(again.join().unwrap(), Decision::Denied);
    }

    #[test]
    fn always_keeps_an_exact_command_in_its_folder() {
        let (approvals, _shown) = approvals(5000);
        let ask = |approvals: &Arc<Approvals>, command: &str, folder: &str| {
            let approvals = approvals.clone();
            let request = Request {
                agent: 4,
                tool: "run_command".into(),
                detail: command.into(),
                scope: "tab".into(),
                folder: Some(folder.into()),
                ..Default::default()
            };
            std::thread::spawn(move || approvals.ask(request))
        };
        let first = ask(&approvals, "npm test", r"C:\app");
        let id = wait_for_prompt(&approvals);
        assert_eq!(
            approvals.current().unwrap().folder.as_deref(),
            Some(r"C:\app")
        );
        let (_, rule) = approvals.answer_remembering(id, true, Remember::Always);
        assert_eq!(
            rule,
            Some(Rule {
                command: "npm test".into(),
                folder: r"C:\app".into()
            })
        );
        assert_eq!(first.join().unwrap(), Decision::Allowed);
        // The same command in the same folder, written differently: allowed.
        assert_eq!(
            ask(&approvals, "npm test", r"c:\APP\").join().unwrap(),
            Decision::Allowed
        );
        // Anything else is asked.
        for (command, folder) in [("npm test ", r"C:\app"), ("npm test", r"C:\other")] {
            let other = ask(&approvals, command, folder);
            let id = wait_for_prompt(&approvals);
            approvals.answer(id, false);
            assert_eq!(other.join().unwrap(), Decision::Denied);
            approvals.reopen();
        }
        // Rules from the settings replace these.
        approvals.set_rules(Vec::new());
        let gone = ask(&approvals, "npm test", r"C:\app");
        let id = wait_for_prompt(&approvals);
        approvals.answer(id, false);
        assert_eq!(gone.join().unwrap(), Decision::Denied);
    }

    #[test]
    fn always_is_only_kept_for_commands_with_a_folder() {
        let (approvals, _shown) = approvals(5000);
        let waiting = {
            let approvals = approvals.clone();
            std::thread::spawn(move || {
                approvals.ask(Request {
                    agent: 2,
                    tool: "free_port".into(),
                    detail: "3000".into(),
                    scope: "3000".into(),
                    ..Default::default()
                })
            })
        };
        let id = wait_for_prompt(&approvals);
        assert_eq!(approvals.current().unwrap().folder, None);
        let (_, rule) = approvals.answer_remembering(id, true, Remember::Always);
        assert_eq!(rule, None);
        assert_eq!(waiting.join().unwrap(), Decision::Allowed);
    }

    /// What the agent of `tab` asks by itself.
    fn question(tab: &str) -> Request {
        Request {
            session: Some(tab.into()),
            folder: Some("C:\\code".into()),
            ..request("agent_command", "npm test")
        }
    }

    fn asked(approvals: &Arc<Approvals>, request: Request) -> std::thread::JoinHandle<Decision> {
        let approvals = approvals.clone();
        std::thread::spawn(move || approvals.ask(request))
    }

    #[test]
    fn a_question_is_allowed_once_whatever_the_answer_asks_for() {
        for remember in [Remember::TenMinutes, Remember::Always] {
            let (approvals, _) = approvals(20);
            let first = question("a");
            let ask = asked(&approvals, first.clone());
            let id = wait_for_prompt(&approvals);
            // It outlives an ordinary request's time and names its folder.
            std::thread::sleep(Duration::from_millis(60));
            let shown = approvals.current().unwrap();
            assert_eq!((shown.id, shown.folder), (id, first.folder.clone()));
            assert_eq!(
                approvals.answer_remembering(id, true, remember),
                (true, None)
            );
            assert_eq!(ask.join().unwrap(), Decision::Allowed);
            let again = asked(&approvals, first);
            assert!(approvals.answer(wait_for_prompt(&approvals), false));
            assert_eq!(again.join().unwrap(), Decision::Denied);
        }
    }

    #[test]
    fn typing_in_a_tab_ends_its_questions_and_no_others() {
        let (approvals, shown) = approvals(10_000);
        let shown_one = asked(&approvals, question("a"));
        wait_for_prompt(&approvals);
        let waiting = asked(&approvals, question("a"));
        wait_for(|| approvals.state.lock().waiting.len() == 1);
        let other = asked(&approvals, question("b"));
        wait_for(|| approvals.state.lock().waiting.len() == 2);
        approvals.answered_in_tab("c");
        assert_eq!(approvals.state.lock().waiting.len(), 2);
        approvals.answered_in_tab("a");
        assert_eq!(shown_one.join().unwrap(), Decision::Cancelled);
        assert_eq!(waiting.join().unwrap(), Decision::Cancelled);
        let id = wait_for_prompt(&approvals);
        assert_eq!(approvals.current().unwrap().session.as_deref(), Some("b"));
        assert!(!approvals.hand_back(id + 1));
        assert!(approvals.hand_back(id));
        assert_eq!(other.join().unwrap(), Decision::Cancelled);
        assert_eq!(shown.lock().last(), Some(&None));
        // An agent's request over MCP has no tab to go back to.
        let action = asked(&approvals, request("run_command", "dir"));
        assert!(!approvals.hand_back(wait_for_prompt(&approvals)));
        approvals.cancel_all();
        assert_eq!(action.join().unwrap(), Decision::Cancelled);
    }

    #[test]
    fn questions_and_requests_wait_in_places_of_their_own() {
        let (approvals, _) = approvals(10_000);
        let mut asks = vec![asked(&approvals, question("a"))];
        wait_for_prompt(&approvals);
        for _ in 0..MAX_QUESTIONS {
            asks.push(asked(&approvals, question("a")));
        }
        wait_for(|| approvals.state.lock().waiting.len() == MAX_QUESTIONS);
        assert_eq!(approvals.ask(question("a")), Decision::QueueFull);
        asks.push(asked(&approvals, request("run_command", "dir")));
        wait_for(|| approvals.state.lock().waiting.len() == MAX_QUESTIONS + 1);
        approvals.cancel_all();
        for ask in asks {
            assert_eq!(ask.join().unwrap(), Decision::Cancelled);
        }
    }
}
