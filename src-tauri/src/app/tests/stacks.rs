use super::*;
use crate::models::{MemberState, Stack, StackMember, StackPhase, StackStatus, WaitFor};
use std::time::Instant;

type Events = Arc<Mutex<Vec<(Instant, StackStatus)>>>;

/// A fixture whose stack changes are recorded with when they happened.
fn stack_fixture() -> (Fixture, Events) {
    let f = fixture();
    let events: Events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    f.state.attach_stack_sink(Box::new(move |status| {
        seen.lock().push((Instant::now(), status))
    }));
    (f, events)
}

impl Fixture {
    fn member(&self, command: &str) -> String {
        let project = self.project(command);
        let id = project.id.clone();
        self.state.save_project(project).unwrap();
        id
    }

    fn stack(&self, members: &[(&str, WaitFor, u32)]) -> String {
        let stack = Stack {
            id: uuid::Uuid::new_v4().to_string(),
            name: "API and web".into(),
            members: members
                .iter()
                .map(|(id, wait_for, timeout_sec)| StackMember {
                    project_id: (*id).into(),
                    wait_for: *wait_for,
                    timeout_sec: *timeout_sec,
                })
                .collect(),
        };
        let id = stack.id.clone();
        self.state.save_stack(stack).unwrap();
        id
    }

    fn status(&self, stack: &str) -> StackStatus {
        self.state
            .stack_runs
            .statuses()
            .into_iter()
            .find(|s| s.stack_id == stack)
            .unwrap()
    }

    fn until(&self, what: &str, seconds: u64, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(seconds);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting: {what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn live(&self, project: &str) -> Option<SessionInfo> {
        self.state
            .sessions_of(project)
            .into_iter()
            .find(|s| s.status == SessionStatus::Running)
    }
}

/// When member `index` first reached `state`.
fn reached(events: &Events, stack: &str, index: usize, state: MemberState) -> Instant {
    events
        .lock()
        .iter()
        .find(|(_, s)| s.stack_id == stack && s.members[index].state == state)
        .map(|(at, _)| *at)
        .unwrap_or_else(|| panic!("member {index} never reached {state:?}"))
}

/// The members in the order Stop all took them.
fn stop_order(events: &Events, stack: &str) -> Vec<usize> {
    let mut order = Vec::new();
    for (_, status) in events.lock().iter().filter(|(_, s)| s.stack_id == stack) {
        for (index, member) in status.members.iter().enumerate() {
            if member.state == MemberState::Stopping && !order.contains(&index) {
                order.push(index);
            }
        }
    }
    order
}

#[test]
fn members_start_in_order_waiting_for_exit0_ready_and_a_delay_then_stop_in_reverse() {
    let (f, events) = stack_fixture();
    let setup = f.member("exit 0");
    let api = f.member("Start-Sleep 60");
    let web = f.member("Start-Sleep 60");
    let worker = f.member("Start-Sleep 60");
    let stack = f.stack(&[
        (&setup, WaitFor::Exit0, 60),
        (&api, WaitFor::Ready, 60),
        (&web, WaitFor::Delay(1), 120),
        (&worker, WaitFor::Started, 120),
    ]);
    let s = &f.state;
    let first = s.start_stack(&stack).unwrap();
    assert_eq!(first.phase, StackPhase::Starting);
    assert!(first
        .members
        .iter()
        .all(|m| m.state == MemberState::Waiting));

    // The API starts only once the setup step has exited with 0.
    f.until("the API starts", 30, || {
        f.status(&stack).members[1].state == MemberState::Starting
    });
    let ended = s.sessions_of(&setup);
    assert_eq!(ended[0].exit_code, Some(0));
    assert_eq!(f.status(&stack).members[0].state, MemberState::Ready);

    // The web app waits for the API's port.
    f.until("the API session runs", 30, || f.live(&api).is_some());
    let api_session = f.live(&api).unwrap();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(f.status(&stack).members[2].state, MemberState::Waiting);
    assert!(
        s.sessions_of(&web).is_empty(),
        "started before the API was ready"
    );
    s.engine.mark_ready(&api_session.id);

    // The worker waits a second after the web app.
    f.until("the stack is started", 30, || {
        f.status(&stack).phase == StackPhase::Started
    });
    let web_started = reached(&events, &stack, 2, MemberState::Starting);
    let worker_started = reached(&events, &stack, 3, MemberState::Starting);
    assert!(
        worker_started - web_started >= Duration::from_secs(1),
        "the delay was not waited: {:?}",
        worker_started - web_started
    );
    assert!(f.live(&web).is_some() && f.live(&worker).is_some());

    let stopped = s.stop_stack(&stack).unwrap();
    assert_eq!(stopped.phase, StackPhase::Idle);
    assert!(stopped.members.iter().all(|m| m.state == MemberState::Idle));
    assert_eq!(stop_order(&events, &stack), [3, 2, 1, 0]);
    for project in [&api, &web, &worker] {
        assert!(f.live(project).is_none(), "a member still runs");
    }
}

#[test]
fn a_failed_member_stops_the_rest_and_stop_takes_the_started_ones_down() {
    let (f, events) = stack_fixture();
    let api = f.member("Start-Sleep 60");
    let migrate = f.member("exit 3");
    let web = f.member("Start-Sleep 60");
    let stack = f.stack(&[
        (&api, WaitFor::Started, 120),
        (&migrate, WaitFor::Exit0, 60),
        (&web, WaitFor::Started, 120),
    ]);
    let s = &f.state;
    s.start_stack(&stack).unwrap();
    assert_eq!(code(s.start_stack(&stack)), ErrorCode::Busy);
    f.until("the stack fails", 30, || {
        f.status(&stack).phase == StackPhase::Failed
    });
    let status = f.status(&stack);
    assert_eq!(status.members[0].state, MemberState::Ready);
    assert_eq!(status.members[1].state, MemberState::Failed);
    assert_eq!(
        status.members[1].message.as_deref(),
        Some("Exited with code 3.")
    );
    assert_eq!(status.members[2].state, MemberState::Idle);
    thread::sleep(Duration::from_millis(300));
    assert!(
        s.sessions_of(&web).is_empty(),
        "a member after the failure started"
    );
    assert!(f.live(&api).is_some());

    // "Stop started members".
    s.stop_stack(&stack).unwrap();
    assert!(f.live(&api).is_none());
    assert_eq!(stop_order(&events, &stack), [2, 1, 0]);
}

#[test]
fn a_member_that_times_out_fails_and_stop_cancels_a_start() {
    let (f, _events) = stack_fixture();
    let slow = f.member("Start-Sleep 60");
    let never = f.member("Start-Sleep 60");
    let stack = f.stack(&[(&slow, WaitFor::Exit0, 1), (&never, WaitFor::Started, 120)]);
    let s = &f.state;
    let started = Instant::now();
    s.start_stack(&stack).unwrap();
    f.until("the timeout", 30, || {
        f.status(&stack).phase == StackPhase::Failed
    });
    assert!(started.elapsed() >= Duration::from_secs(1));
    let status = f.status(&stack);
    assert_eq!(
        status.members[0].message.as_deref(),
        Some("Timed out after 1 s.")
    );
    assert!(s.sessions_of(&never).is_empty());
    s.stop_stack(&stack).unwrap();

    // Stop all during a start: the start ends and nothing after it begins.
    let stack = f.stack(&[(&slow, WaitFor::Ready, 60), (&never, WaitFor::Started, 120)]);
    s.start_stack(&stack).unwrap();
    f.until("the first member runs", 30, || f.live(&slow).is_some());
    let stopped = s.stop_stack(&stack).unwrap();
    assert_eq!(stopped.phase, StackPhase::Idle);
    assert!(
        s.stack_runs.active.lock().is_empty(),
        "the start never ended"
    );
    assert!(f.live(&slow).is_none());
    assert!(s.sessions_of(&never).is_empty());
}
