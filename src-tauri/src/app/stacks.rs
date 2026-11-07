//! Stacks: several projects started in order, stopped in reverse.
//!
//! Start all runs on its own thread, one member at a time. Each member is
//! started under its own project lock, the same way the Start button does it;
//! the lock is released before the stack waits, so no two project locks are ever
//! held at once. The status maps here are leaf locks: nothing else is taken, and
//! nothing is sent to the window, while one is held.
use super::AppState;
use crate::{
    error::{AppError, AppResult, ErrorCode},
    models::{
        MemberState, MemberStatus, Readiness, SessionInfo, SessionStatus, Stack, StackPhase,
        StackStatus, WaitFor,
    },
    threads,
};
use parking_lot::{Condvar, Mutex};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

/// How often a waiting member's session is looked at.
const POLL: Duration = Duration::from_millis(100);
/// How long Stop all waits for a Start all it cancelled to notice.
const CANCEL_WAIT: Duration = Duration::from_secs(30);

pub type StackSink = Box<dyn Fn(StackStatus) + Send + Sync>;

/// One Start all in progress.
#[derive(Default)]
pub(super) struct Run {
    cancelled: AtomicBool,
    done: Mutex<bool>,
    finished: Condvar,
}

impl Run {
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn finish(&self) {
        *self.done.lock() = true;
        self.finished.notify_all();
    }

    fn wait(&self, timeout: Duration) {
        let mut done = self.done.lock();
        if !*done {
            self.finished
                .wait_while_for(&mut done, |done| !*done, timeout);
        }
    }
}

#[derive(Default)]
pub(crate) struct Runs {
    statuses: Mutex<HashMap<String, StackStatus>>,
    /// The Start all of each stack, while it runs.
    pub(super) active: Mutex<HashMap<String, Arc<Run>>>,
    sink: std::sync::OnceLock<StackSink>,
}

impl Runs {
    pub(crate) fn statuses(&self) -> Vec<StackStatus> {
        self.statuses.lock().values().cloned().collect()
    }

    /// Moves a stack into `phase`. Each member gets `state`, or keeps the one it
    /// has when `state` is `None`. Only a stop may interrupt a start.
    fn begin(
        &self,
        stack: &Stack,
        phase: StackPhase,
        state: Option<MemberState>,
    ) -> AppResult<StackStatus> {
        let mut statuses = self.statuses.lock();
        let current = statuses.get(&stack.id);
        if let Some(current) = current {
            let stopping_a_start =
                phase == StackPhase::Stopping && current.phase == StackPhase::Starting;
            if current.phase.busy() && !stopping_a_start {
                return Err(busy(current.phase));
            }
        }
        let kept = |project_id: &str| {
            current
                .and_then(|c| c.members.iter().find(|m| m.project_id == project_id))
                .cloned()
        };
        let status = StackStatus {
            stack_id: stack.id.clone(),
            phase,
            members: stack
                .members
                .iter()
                .map(|m| match state {
                    Some(state) => MemberStatus {
                        project_id: m.project_id.clone(),
                        state,
                        message: None,
                    },
                    None => kept(&m.project_id).unwrap_or(MemberStatus {
                        project_id: m.project_id.clone(),
                        state: MemberState::Idle,
                        message: None,
                    }),
                })
                .collect(),
        };
        statuses.insert(stack.id.clone(), status.clone());
        Ok(status)
    }

    /// Changes a stack's status and tells the window.
    fn update(&self, stack_id: &str, change: impl FnOnce(&mut StackStatus)) {
        let status = {
            let mut statuses = self.statuses.lock();
            let Some(status) = statuses.get_mut(stack_id) else {
                return;
            };
            change(status);
            status.clone()
        };
        self.send(status);
    }

    fn set_member(
        &self,
        stack_id: &str,
        index: usize,
        state: MemberState,
        message: Option<String>,
    ) {
        self.update(stack_id, |status| {
            if let Some(member) = status.members.get_mut(index) {
                member.state = state;
                member.message = message;
            }
        });
    }

    fn send(&self, status: StackStatus) {
        if let Some(sink) = self.sink.get() {
            sink(status);
        }
    }

    fn phase(&self, stack_id: &str) -> Option<StackPhase> {
        self.statuses.lock().get(stack_id).map(|s| s.phase)
    }

    fn forget(&self, stack_id: &str) {
        self.statuses.lock().remove(stack_id);
    }
}

fn busy(phase: StackPhase) -> AppError {
    let text = if phase == StackPhase::Stopping {
        "This stack is stopping."
    } else {
        "This stack is starting."
    };
    AppError::new(ErrorCode::Busy, text)
}

/// How waiting for one member ended.
enum Outcome {
    Done,
    Failed(String),
    Cancelled,
}

impl AppState {
    /// Where stack status changes go. Set once; later calls are ignored.
    pub fn attach_stack_sink(&self, sink: StackSink) {
        let _ = self.stack_runs.sink.set(sink);
    }

    fn stack(&self, id: &str) -> AppResult<Stack> {
        self.store
            .lock()
            .stacks
            .iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or_else(|| AppError::not_found("Stack not found."))
    }

    fn not_busy(&self, id: &str) -> AppResult<()> {
        match self.stack_runs.phase(id) {
            Some(phase) if phase.busy() => Err(busy(phase)),
            _ => Ok(()),
        }
    }

    pub fn save_stack(&self, stack: Stack) -> AppResult<Vec<Stack>> {
        self.not_busy(&stack.id)?;
        let id = stack.id.clone();
        let stacks = self.store.lock().save_stack(stack)?;
        // Old states would sit beside the wrong members.
        self.stack_runs.forget(&id);
        Ok(stacks)
    }

    pub fn remove_stack(&self, id: &str) -> AppResult<Vec<Stack>> {
        self.not_busy(id)?;
        let stacks = self.store.lock().remove_stack(id)?;
        self.stack_runs.forget(id);
        Ok(stacks)
    }

    /// Starts the members in order on a thread of its own and returns at once.
    pub fn start_stack(&self, id: &str) -> AppResult<StackStatus> {
        let stack = self.stack(id)?;
        if stack.members.is_empty() {
            return Err(AppError::invalid("Add at least one project to the stack."));
        }
        let state = self
            .this
            .upgrade()
            .ok_or_else(|| AppError::new(ErrorCode::ShuttingDown, "OLUZA Shell is closing."))?;
        let status =
            self.stack_runs
                .begin(&stack, StackPhase::Starting, Some(MemberState::Waiting))?;
        let run = Arc::new(Run::default());
        self.stack_runs
            .active
            .lock()
            .insert(stack.id.clone(), run.clone());
        self.stack_runs.send(status.clone());
        tracing::info!(
            stack = stack.id,
            members = stack.members.len(),
            "stack starting"
        );
        let (thread_run, recover_run) = (run.clone(), run.clone());
        let (recover_state, recover_id) = (state.clone(), stack.id.clone());
        let spawned = threads::spawn_with(
            "oluza-stack",
            move || {
                state.run_stack(&stack, &thread_run);
                state.stack_runs.active.lock().remove(&stack.id);
                thread_run.finish();
            },
            // After a panic: show the stack as failed, and let a waiting stop go on.
            move |_| {
                let runs = &recover_state.stack_runs;
                runs.active.lock().remove(&recover_id);
                runs.update(&recover_id, |s| {
                    if s.phase == StackPhase::Starting {
                        s.phase = StackPhase::Failed;
                    }
                });
                recover_run.finish();
            },
        );
        if let Err(error) = spawned {
            self.stack_runs.active.lock().remove(id);
            run.finish();
            self.stack_runs.update(id, |s| s.phase = StackPhase::Idle);
            return Err(AppError::io(format!("Cannot start the stack: {error}")));
        }
        Ok(status)
    }

    fn run_stack(&self, stack: &Stack, run: &Run) {
        for (index, member) in stack.members.iter().enumerate() {
            if run.cancelled() {
                return;
            }
            self.stack_runs
                .set_member(&stack.id, index, MemberState::Starting, None);
            let outcome = match self.start_member(&member.project_id) {
                Ok(session) => self.wait_for(&session.id, member.wait_for, member.timeout_sec, run),
                Err(error) => Outcome::Failed(error.message),
            };
            match outcome {
                Outcome::Done => {
                    self.stack_runs
                        .set_member(&stack.id, index, MemberState::Ready, None)
                }
                Outcome::Cancelled => return,
                Outcome::Failed(message) => {
                    tracing::warn!(
                        stack = stack.id,
                        project = member.project_id,
                        "stack member failed"
                    );
                    self.stack_runs.update(&stack.id, |status| {
                        // A stop that began meanwhile owns the status now.
                        if status.phase != StackPhase::Starting {
                            return;
                        }
                        status.phase = StackPhase::Failed;
                        for (i, m) in status.members.iter_mut().enumerate() {
                            if i == index {
                                m.state = MemberState::Failed;
                                m.message = Some(message.clone());
                            } else if i > index {
                                m.state = MemberState::Idle;
                            }
                        }
                    });
                    return;
                }
            }
        }
        if !run.cancelled() {
            tracing::info!(stack = stack.id, "stack started");
            self.stack_runs.update(&stack.id, |status| {
                if status.phase == StackPhase::Starting {
                    status.phase = StackPhase::Started;
                }
            });
        }
    }

    /// Starts one project under its own lock, or takes its run if it is running.
    fn start_member(&self, project_id: &str) -> AppResult<SessionInfo> {
        let lock = self.project_lock(project_id);
        let _operation = lock.lock();
        self.supervisor.cancel(project_id);
        let running = self
            .sessions_of(project_id)
            .into_iter()
            .find(|s| s.status == SessionStatus::Running);
        match running {
            Some(session) => Ok(session),
            None => self.start_project_locked(project_id),
        }
    }

    /// Waits, holding no lock, until the session reaches `wait_for`.
    fn wait_for(
        &self,
        session_id: &str,
        wait_for: WaitFor,
        timeout_sec: u32,
        run: &Run,
    ) -> Outcome {
        let limit = match wait_for {
            WaitFor::Delay(seconds) => seconds,
            _ => timeout_sec,
        };
        let deadline = Instant::now() + Duration::from_secs(u64::from(limit));
        loop {
            if run.cancelled() {
                return Outcome::Cancelled;
            }
            let Some(session) = self.engine.list().into_iter().find(|s| s.id == session_id) else {
                return Outcome::Failed("The project's session was closed.".into());
            };
            let exited = session.status == SessionStatus::Exited;
            let code = session.exit_code;
            let ended = || match code {
                Some(code) => format!("Exited with code {code}."),
                None => "Exited.".into(),
            };
            match wait_for {
                WaitFor::Started => return Outcome::Done,
                WaitFor::Ready => match session.readiness {
                    Some(Readiness::Ready) => return Outcome::Done,
                    None => {
                        return Outcome::Failed(
                            "Ports can't be detected for this project's shell; wait for \"started\" or a delay instead.".into(),
                        )
                    }
                    Some(Readiness::Starting) if exited => {
                        return Outcome::Failed(format!("{} No port was opened.", ended()))
                    }
                    Some(Readiness::Starting) => {}
                },
                WaitFor::Exit0 if exited => {
                    return if code == Some(0) {
                        Outcome::Done
                    } else {
                        Outcome::Failed(ended())
                    }
                }
                WaitFor::Exit0 => {}
                WaitFor::Delay(_) if exited && code != Some(0) => return Outcome::Failed(ended()),
                WaitFor::Delay(_) => {}
            }
            if Instant::now() >= deadline {
                return match wait_for {
                    WaitFor::Delay(_) => Outcome::Done,
                    _ => Outcome::Failed(format!("Timed out after {limit} s.")),
                };
            }
            std::thread::sleep(POLL);
        }
    }

    /// Cancels a Start all in progress, then stops the members in reverse order,
    /// each under its own lock.
    pub fn stop_stack(&self, id: &str) -> AppResult<StackStatus> {
        let stack = self.stack(id)?;
        // The states stay shown until each member is stopped.
        let status = self.stack_runs.begin(&stack, StackPhase::Stopping, None)?;
        self.stack_runs.send(status);
        let run = self.stack_runs.active.lock().get(id).cloned();
        if let Some(run) = run {
            run.cancelled.store(true, Ordering::SeqCst);
            run.wait(CANCEL_WAIT);
        }
        tracing::info!(stack = id, "stack stopping");
        let mut first_error = None;
        for (index, member) in stack.members.iter().enumerate().rev() {
            self.stack_runs
                .set_member(id, index, MemberState::Stopping, None);
            match self.stop_project(&member.project_id) {
                Ok(()) => self
                    .stack_runs
                    .set_member(id, index, MemberState::Idle, None),
                Err(error) => {
                    self.stack_runs.set_member(
                        id,
                        index,
                        MemberState::Failed,
                        Some(error.message.clone()),
                    );
                    first_error.get_or_insert(error);
                }
            }
        }
        let phase = if first_error.is_some() {
            StackPhase::Failed
        } else {
            StackPhase::Idle
        };
        self.stack_runs.update(id, |status| status.phase = phase);
        match first_error {
            Some(error) => Err(error),
            None => self
                .stack_runs
                .statuses
                .lock()
                .get(id)
                .cloned()
                .ok_or_else(|| AppError::not_found("Stack not found.")),
        }
    }

    pub fn restart_stack(&self, id: &str) -> AppResult<StackStatus> {
        self.stop_stack(id)?;
        self.start_stack(id)
    }
}
