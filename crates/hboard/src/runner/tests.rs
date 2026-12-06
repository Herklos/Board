use super::*;
use std::collections::VecDeque;

struct Fake {
    starts: usize,
    stops: usize,
    status: Status,
    reject: bool,
    billing: Billing,
}

impl Adapter for Fake {
    #[expect(
        clippy::unnecessary_literal_bound,
        reason = "implements the instance-id trait"
    )]
    fn id(&self) -> &str {
        "fake"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            start: true,
            status: true,
            interrupt: true,
            stop: true,
            billing: self.billing,
            harnesses: &["fake"],
        }
    }

    fn start(&mut self, spec: StartSpec<'_>) -> Result<SessionRef, Failure> {
        assert_eq!(spec.initial_text, "fixed");
        self.starts += 1;
        if self.reject {
            Err(Failure::Rejected)
        } else {
            Ok(SessionRef("CANARY_NOT_FOR_OUTPUT".into()))
        }
    }

    fn status(&mut self, _: &SessionRef) -> Result<Status, Failure> {
        Ok(match self.status {
            Status::Working => Status::Working,
            Status::WaitingForHuman => Status::WaitingForHuman,
            Status::Done => Status::Done,
            Status::Failed(reason) => Status::Failed(reason),
        })
    }

    fn interrupt(&mut self, _: &SessionRef) -> Result<(), Failure> {
        Ok(())
    }

    fn stop(&mut self, _: &SessionRef) -> Result<(), Failure> {
        self.stops += 1;
        Ok(()) // Deliberately leaves the session alive.
    }
}

struct Queue(VecDeque<u64>);

impl QueueSource for Queue {
    fn claimable(&mut self, key: &QueueKey, wait: Duration) -> Result<u64, Failure> {
        assert_eq!((&*key.project, &*key.role, &*key.team), ("p", "r", "t"));
        assert_eq!(key.domains, ["d"]);
        assert_eq!((&*key.harness, &*key.model_family), ("fake", "local"));
        assert_eq!(wait, Duration::from_secs(17));
        Ok(self.0.pop_front().unwrap_or(1))
    }
}

struct Time(u64);

#[test]
fn queue_refusal_is_journaled_once_and_stops_role() {
    struct Refused(usize);
    impl QueueSource for Refused {
        fn claimable(&mut self, _: &QueueKey, _: Duration) -> Result<u64, Failure> {
            self.0 += 1;
            Err(Failure::DomainNotHeld)
        }
    }

    let mut fixture = Fixture::new();
    let mut owner = OwnerRun::acquire(fixture.dir.clone()).unwrap();
    let mut queue = Refused(0);
    for _ in 0..2 {
        owner
            .cycle(
                &mut fixture.runner,
                &mut fixture.adapter,
                &mut queue,
                &fixture.time,
                Duration::ZERO,
            )
            .unwrap();
    }
    assert_eq!(queue.0, 1);
    assert_eq!(fixture.adapter.starts, 0);
    let journal = std::fs::read_to_string(fixture.dir.join("runner/runner.log")).unwrap();
    assert_eq!(journal.lines().count(), 1);
    assert!(journal.ends_with(" queue stopped E-RUN-016\n"));
}

impl Clock for Time {
    fn unix_seconds(&self) -> u64 {
        self.0
    }
}

struct Fixture {
    runner: RoleRunner,
    adapter: Fake,
    queue: Queue,
    time: Time,
    dir: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("hboard-runner-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        Self {
            runner: RoleRunner::new(
                QueueKey {
                    project: "p".into(),
                    role: "r".into(),
                    team: "t".into(),
                    domains: vec!["d".into()],
                    harness: "fake".into(),
                    model_family: "local".into(),
                },
                dir.clone(),
                "fixed".into(),
                Limits {
                    daily_starts: 2,
                    daily_tokens: None,
                    cooldown_seconds: 10,
                    consecutive_failures: 2,
                },
            ),
            adapter: Fake {
                starts: 0,
                stops: 0,
                status: Status::Working,
                reject: false,
                billing: Billing::Local,
            },
            queue: Queue(VecDeque::new()),
            time: Time(0),
            dir,
        }
    }

    fn tick(&mut self) -> Option<Event> {
        let event = self
            .runner
            .tick(
                &mut self.adapter,
                &mut self.queue,
                &self.time,
                &self.dir.join("stop"),
                Duration::from_secs(17),
            )
            .unwrap();
        if let Some(event) = event {
            journal(&self.dir.join("journal"), self.time.0, event).unwrap();
        }
        event
    }
}

#[test]
fn declared_billing_must_match_adapter_capabilities() {
    let mut local = Fixture::new();
    local.runner.declared_billing = Some(Billing::Local);
    local.tick();
    assert_eq!(local.adapter.starts, 1);

    let mut paid = Fixture::new();
    paid.adapter.billing = Billing::ApiKey;
    paid.runner.declared_billing = Some(Billing::Local);
    paid.tick();
    assert_eq!(paid.adapter.starts, 0);

    let mut matching = Fixture::new();
    matching.adapter.billing = Billing::ApiKey;
    matching.runner.declared_billing = Some(Billing::ApiKey);
    matching.tick();
    assert_eq!(matching.adapter.starts, 1);
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn restored_quota_rolls_over_at_utc_midnight_with_injected_clock() {
    let mut f = Fixture::new();
    let path = f.dir.join("intent.json");
    let mut store = durable::Store::load(path.clone()).unwrap();
    store
        .start(
            172_798,
            durable::Counts {
                day: 1,
                starts: 2,
                failures: 1,
                last_start: 172_798,
                retry_at: 172_799,
            },
        )
        .unwrap();
    let store = durable::Store::load(path).unwrap();
    f.runner
        .restore_counts(store.intent.as_ref().unwrap().counts);
    f.runner.store = Some(store);
    f.time = Time(172_799);
    assert!(f.tick().is_none());
    assert_eq!(f.runner.failures, 1);
    f.time = Time(172_800);
    assert!(matches!(f.tick(), Some(Event::Started)));
    assert_eq!(f.runner.day, 2);
    assert_eq!(f.runner.starts, 1);
}

#[test]
fn live_session_and_ignored_stop_never_duplicate() {
    let mut f = Fixture::new();
    assert!(matches!(f.tick(), Some(Event::Started)));
    assert!(f.tick().is_none());
    f.adapter.status = Status::WaitingForHuman;
    assert!(f.tick().is_none());
    let stop = f.dir.join("stop");
    std::fs::write(&stop, "").unwrap();
    assert!(matches!(f.tick(), Some(Event::StopRequested)));
    assert_eq!(f.adapter.stops, 1);
    std::fs::remove_file(stop).unwrap();
    assert!(f.tick().is_none());
    assert_eq!(f.adapter.starts, 1);
}

#[test]
fn daily_limit_resets_on_utc_day_boundary() {
    let mut f = Fixture::new();
    f.adapter.status = Status::Done;
    for _ in 0..2 {
        assert!(matches!(f.tick(), Some(Event::Started)));
        assert!(matches!(f.tick(), Some(Event::Done)));
        assert!(f.tick().is_none(), "completion imposes a cooldown");
        f.time.0 += 10;
    }
    f.time.0 = 86_399;
    assert!(f.tick().is_none());
    f.time.0 = 86_400;
    assert!(matches!(f.tick(), Some(Event::Started)));
}

#[test]
fn failure_cooldown_and_breaker() {
    let mut f = Fixture::new();
    assert!(matches!(f.tick(), Some(Event::Started)));
    f.adapter.status = Status::Failed(Failure::SessionFailed);
    assert!(matches!(
        f.tick(),
        Some(Event::Failed(Failure::SessionFailed))
    ));
    f.time.0 = 9;
    assert!(f.tick().is_none());
    f.time.0 = 10;
    f.adapter.reject = true;
    assert!(matches!(f.tick(), Some(Event::Failed(Failure::Rejected))));
    f.time.0 = 86_400;
    assert!(f.tick().is_none());
}

#[test]
fn count_only_queue_and_redacted_journal() {
    let mut f = Fixture::new();
    f.queue.0.push_back(0);
    assert!(f.tick().is_none());
    let stop = f.dir.join("stop");
    std::fs::write(&stop, "").unwrap();
    assert!(f.tick().is_none());
    assert_eq!(f.adapter.starts, 0);
    std::fs::remove_file(stop).unwrap();
    assert!(matches!(f.tick(), Some(Event::Started)));
    f.adapter.status = Status::Done;
    assert!(matches!(f.tick(), Some(Event::Done)));
    assert_eq!(
        std::fs::read_to_string(f.dir.join("journal")).unwrap(),
        "0 started\n0 ended done\n"
    );
}

#[test]
fn owner_lock_blocks_overlapping_runners() {
    let f = Fixture::new();
    let owner = OwnerRun::acquire(f.dir.clone()).unwrap();
    assert_eq!(
        OwnerRun::acquire(f.dir.clone()).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    drop(owner);
    let _next_owner = OwnerRun::acquire(f.dir.clone()).unwrap();
}
