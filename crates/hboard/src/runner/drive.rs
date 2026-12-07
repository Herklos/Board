use super::{
    config, http::HttpQueue, opencode, Adapter, Billing, Capabilities, Clock, Event, Failure,
    OwnerRun, QueueSource, RoleRunner, SessionRef, StartSpec, Status,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex},
};

const TICK: Duration = Duration::from_millis(250);

pub(super) struct WallClock;

impl Clock for WallClock {
    fn unix_seconds(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    }
}

struct Fake;

impl Adapter for Fake {
    fn id(&self) -> &'static str {
        "fake"
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            start: true,
            status: true,
            interrupt: true,
            stop: true,
            billing: Billing::Local,
            harnesses: &["fake", "fixture"],
        }
    }
    fn start(&mut self, _: StartSpec<'_>) -> Result<SessionRef, Failure> {
        Ok(SessionRef("fake".into()))
    }
    fn status(&mut self, _: &SessionRef) -> Result<Status, Failure> {
        Ok(Status::Done)
    }
    fn interrupt(&mut self, _: &SessionRef) -> Result<(), Failure> {
        Ok(())
    }
    fn stop(&mut self, _: &SessionRef) -> Result<(), Failure> {
        Ok(())
    }
}

struct Worker {
    role: RoleRunner,
    queue: HttpQueue,
    adapter: opencode::DrivenAdapter,
}

impl Worker {
    fn run(&mut self, owner: &OwnerRun, stop: &AtomicBool) -> io::Result<()> {
        let result = self.drive(owner, stop);
        if result.is_err() {
            stop.store(true, Ordering::Relaxed);
        }
        let shutdown = self.shutdown(owner);
        result.and(shutdown)
    }

    fn drive(&mut self, owner: &OwnerRun, stop: &AtomicBool) -> io::Result<()> {
        let marker = owner.root.join("runner/runner.stop");
        while !stop.load(Ordering::Relaxed) {
            self.adapter.maintain();
            self.queue.declare_opencode(self.adapter.declaration());
            if marker
                .try_exists()
                .map_err(|_redacted| error("E-RUN-053"))?
            {
                stop.store(true, Ordering::Relaxed);
                break;
            }
            if self.role.live.is_some() || !self.role.can_start(WallClock.unix_seconds()) {
                match self.queue.reoffer(self.role.queue_key(), Duration::ZERO) {
                    Ok(_) | Err(Failure::Unavailable | Failure::SessionFailed) => {}
                    Err(reason) => {
                        self.record(owner, Event::QueueStopped(reason))?;
                        break;
                    }
                }
            }
            if !stop.load(Ordering::Relaxed) {
                if let Some(event) = self
                    .adapter
                    .tick(
                        &mut self.role,
                        &mut self.queue,
                        &WallClock,
                        || {
                            if stop.load(Ordering::Relaxed) {
                                Ok(true)
                            } else {
                                marker.try_exists()
                            }
                        },
                        Duration::ZERO,
                    )
                    .map_err(|_redacted| error("E-RUN-053"))?
                {
                    self.record(owner, event)?;
                    if let Event::QueueStopped(Failure::OpenCode(code @ "E-RUN-071")) = event {
                        return Err(error(code));
                    }
                    if matches!(event, Event::QueueStopped(_)) {
                        break;
                    }
                }
            }
            std::thread::sleep(TICK);
        }
        Ok(())
    }

    fn shutdown(&mut self, owner: &OwnerRun) -> io::Result<()> {
        let Some(session) = self.role.live.take() else {
            return Ok(());
        };
        let logged = self.record(owner, Event::StopRequested);
        let adapter = self.adapter.as_mut();
        let _ = adapter.interrupt(&session);
        let _ = adapter.stop(&session);
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            let status = adapter.status(&session);
            if matches!(
                &status,
                Ok(Status::Failed(Failure::T3(super::t3::DURATION_LIMIT)))
            ) {
                let event = Event::Failed(Failure::T3(super::t3::DURATION_LIMIT));
                self.role.persist(super::terminal_phase(event))?;
                let ended = self.record(owner, event);
                return logged.and(ended);
            }
            if matches!(&status, Ok(Status::Failed(Failure::T3(super::t3::LOST)))) {
                self.role.persist(super::durable::Phase::Ended {
                    outcome: super::durable::Outcome::Failed,
                    reason: Some(super::durable::EndReason::LostAfterRestart),
                })?;
                return logged.and_then(|()| Err(error("E-RUN-054")));
            }
            if matches!(status, Ok(Status::Done | Status::Failed(_))) {
                self.role.persist(super::durable::Phase::ended(
                    super::durable::Outcome::Stopped,
                ))?;
                return logged;
            }
            std::thread::sleep(TICK);
        }
        logged.and_then(|()| Err(error("E-RUN-054")))
    }

    fn record(&self, owner: &OwnerRun, event: Event) -> io::Result<()> {
        super::journal_for(
            &owner.root.join("runner/runner.log"),
            WallClock.unix_seconds(),
            event,
            Some(self.role.queue_key()),
        )
        .map_err(|_redacted| error("E-RUN-053"))
    }
}

fn error(code: &'static str) -> io::Error {
    io::Error::other(code)
}

/// Run configured roles under the exclusive owner lock.
///
/// # Errors
/// Returns only fixed configuration, lifecycle or runtime diagnostics.
pub fn run(root: PathBuf, plan: config::Plan) -> io::Result<()> {
    let stop = Arc::new(AtomicBool::new(false));
    #[cfg(unix)]
    let _signals = shutdown_signals(Arc::clone(&stop))?;
    run_until_stopped(root, plan, &stop)
}

#[cfg(unix)]
fn shutdown_signals(stop: Arc<AtomicBool>) -> io::Result<tokio::runtime::Runtime> {
    use tokio::signal::unix::{signal, SignalKind};

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|_redacted| error("E-RUN-056"))?;
    let (mut terminate, mut interrupt) = {
        let _entered = runtime.enter();
        (
            signal(SignalKind::terminate()).map_err(|_redacted| error("E-RUN-056"))?,
            signal(SignalKind::interrupt()).map_err(|_redacted| error("E-RUN-056"))?,
        )
    };
    runtime.spawn(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        stop.store(true, Ordering::Relaxed);
    });
    Ok(runtime)
}

#[expect(
    clippy::too_many_lines,
    reason = "Prepare all roles before spawning any workers"
)]
fn run_until_stopped(root: PathBuf, plan: config::Plan, stop: &AtomicBool) -> io::Result<()> {
    let owner = OwnerRun::acquire(root).map_err(|_redacted| error("E-RUN-052"))?;
    let runtime = owner.root.join("runner");
    let intents = runtime.join("intents");
    super::durable::directory(&runtime).map_err(|_redacted| error("E-RUN-100"))?;
    super::durable::directory(&intents).map_err(|_redacted| error("E-RUN-100"))?;
    let queue = plan.queue.ok_or_else(|| error("E-RUN-011"))?;
    let queue_secret = queue.credential()?;
    for (name, instance) in &plan.adapters {
        if !matches!(
            instance.kind.as_deref().unwrap_or(name),
            "fake" | "opencode" | "t3" | "acp"
        ) {
            return Err(error("E-RUN-050"));
        }
    }
    let mut directories = std::collections::BTreeSet::new();
    let mut workers = Vec::new();
    let mut t3_connections = BTreeMap::new();
    let lifecycle = opencode::Lifecycle::from_env();
    for (name, mut role) in plan.roles {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let instance = plan.adapters.get(&name).ok_or_else(|| error("E-RUN-050"))?;
        let store = super::durable::Store::for_role(
            &intents,
            &name,
            &role.queue_key().project,
            &role.queue_key().role,
        )?;
        if let Some(intent) = &store.intent {
            role.restore_counts(intent.counts);
            match intent.phase {
                super::durable::Phase::Starting => {
                    role.retry_at = role
                        .retry_at
                        .max(intent.at.saturating_add(role.limits.cooldown_seconds));
                }
                super::durable::Phase::Started { .. } | super::durable::Phase::Ended { .. } => {}
            }
        }
        let uncertain = store
            .intent
            .as_ref()
            .is_some_and(|intent| matches!(intent.phase, super::durable::Phase::Starting));
        let resume = !store
            .intent
            .as_ref()
            .is_some_and(|intent| matches!(intent.phase, super::durable::Phase::Ended { .. }));
        role.store = Some(store);
        let mut expected = role
            .store
            .as_ref()
            .and_then(|store| store.intent.as_ref())
            .and_then(|intent| {
                if let super::durable::Phase::Started { session, .. } = &intent.phase {
                    Some(session.clone())
                } else {
                    None
                }
            });
        if uncertain {
            super::append_journal(
                &runtime.join("runner.log"),
                "E-RUN-104 start outcome unknown after restart\n",
            )
            .map_err(|_redacted| error("E-RUN-053"))?;
            role.persist(super::durable::Phase::Ended {
                outcome: super::durable::Outcome::Failed,
                reason: Some(super::durable::EndReason::Unknown),
            })?;
        }
        let mut source = queue.source()?;
        let kind = instance.kind.as_deref().unwrap_or(&name);
        role.declare_queue(&mut source, kind, &name);
        let mut adapter: opencode::DrivenAdapter = if kind == "acp" {
            let command = instance.command.clone().ok_or_else(|| error("E-RUN-141"))?;
            opencode::DrivenAdapter::Other(Box::new(super::acp::Agent::new(
                command.into(),
                instance.args.clone(),
                instance.billing_mode().map_err(error)?,
                instance.opencode_max_seconds(&name).map_err(error)?,
                role.limits
                    .daily_tokens
                    .and_then(|tokens| u64::try_from(tokens).ok()),
                "hboard".into(),
                role.agent_token_env().map(str::to_owned),
                queue.endpoint().to_owned(),
                role.queue_key().project.clone(),
                role.acp_env().to_vec(),
            )))
        } else if kind == "t3" {
            t3_adapter(&mut t3_connections, &name, instance, &queue_secret)?
        } else if kind == "fake" {
            opencode::DrivenAdapter::Other(Box::new(Fake))
        } else {
            let token = instance
                .secret_env
                .as_ref()
                .and_then(|key| std::env::var(key).ok())
                .filter(|value| {
                    !value.is_empty()
                        && *value != queue_secret
                        && value.bytes().all(|byte| byte.is_ascii_graphic())
                })
                .ok_or_else(|| error("E-RUN-051"))?;
            let cwd = role
                .cwd
                .canonicalize()
                .map_err(|_redacted| error("E-RUN-055"))?;
            if !directories.insert(cwd) {
                return Err(error("E-RUN-055"));
            }
            let binary = std::env::current_exe().map_err(|_redacted| error("E-RUN-055"))?;
            if instance.domains.is_some() {
                source.check_agent_scope(token.clone());
            }
            if role.metadata_token_env.is_none() && instance.domains.is_none() {
                source.declare_role_token(&token);
            }
            let state_path = opencode::state::path(
                &owner.root,
                &name,
                &role.queue_key().project,
                &role.queue_key().role,
            );
            let max_seconds = instance.opencode_max_seconds(&name).map_err(error)?;
            let recovered_at = role.store.as_ref().and_then(|store| {
                store
                    .intent
                    .as_ref()
                    .filter(|_| resume)
                    .map(|intent| intent.at)
            });
            let mut adapter = opencode::OpenCode::new(opencode::Settings {
                domains: instance.domains.as_ref().map(|domains| domains.join(",")),
                state_path,
                id: name,
                cwd: role.cwd.clone(),
                binary: "opencode".into(),
                hboard_binary: binary
                    .with_file_name(format!("hboard{}", std::env::consts::EXE_SUFFIX)),
                hboard_url: queue.url.clone(),
                hboard_token: token,
                journal: runtime.join("runner.log"),
                billing: instance.billing_mode().map_err(error)?,
                rules: opencode::render_permissions(&std::mem::take(&mut role.granted_tools)),
            })
            .and_then(|adapter| {
                Ok(adapter
                    .with_role_reload()
                    .with_guards(
                        max_seconds,
                        role.limits.daily_tokens.and_then(|n| u64::try_from(n).ok()),
                        recovered_at,
                    )
                    .with_lifecycle(lifecycle.clone()?))
            })
            .map_err(|reason| error(reason.queue_code()))?;
            match adapter.recover(expected.as_deref(), resume) {
                Ok(opencode::Recovery::Session(session)) => role.live = session,
                Ok(opencode::Recovery::Stopped(reason)) => {
                    if let Some(store) = role.store.as_mut() {
                        if store.intent.is_none() {
                            let at = WallClock.unix_seconds();
                            store.start(at, super::durable::Counts::default())?;
                        }
                    }
                    let published = matches!(reason, super::durable::EndReason::ObsoletePassword);
                    role.persist(super::durable::Phase::Ended {
                        outcome: super::durable::Outcome::Stopped,
                        reason: Some(reason),
                    })?;
                    adapter
                        .clear_stopped_state(published)
                        .map_err(|reason| error(reason.queue_code()))?;
                    let entry = if published {
                        "E-RUN-124 OpenCode stopped: obsolete password\n"
                    } else {
                        "E-RUN-125 OpenCode stopped: unpublished server\n"
                    };
                    super::append_journal(&runtime.join("runner.log"), entry)?;
                    expected = None;
                }
                Err(reason) => {
                    super::append_journal(
                        &runtime.join("runner.log"),
                        &format!(
                            "{} recovery deferred for {}/{}\n",
                            reason.queue_code(),
                            role.queue_key().project,
                            role.queue_key().role
                        ),
                    )
                    .map_err(|_redacted| error("E-RUN-053"))?;
                    continue;
                }
            }
            opencode::DrivenAdapter::OpenCode(Box::new(adapter))
        };
        if let Some(session) = &role.live {
            if role
                .store
                .as_ref()
                .is_some_and(|store| store.intent.is_none())
            {
                let at = WallClock.unix_seconds();
                role.day = at / 86_400;
                role.starts = 1;
                let counts = role.counts(at);
                if let Some(store) = &mut role.store {
                    store.start(at, counts)?;
                }
            }
            role.persist(super::durable::Phase::Started {
                session: session.0.clone(),
                server: adapter.as_mut().server_endpoint(),
            })?;
            super::append_journal(&runtime.join("runner.log"), "OpenCode session adopted\n")?;
        } else if expected.is_some() {
            role.failed(WallClock.unix_seconds(), Failure::SessionFailed);
            role.persist(super::durable::Phase::Ended {
                outcome: super::durable::Outcome::Failed,
                reason: Some(super::durable::EndReason::LostAfterRestart),
            })?;
            super::append_journal(
                &runtime.join("runner.log"),
                "E-RUN-107 session lost after restart\n",
            )?;
        }
        workers.push(Worker {
            role,
            queue: source,
            adapter,
        });
    }
    std::thread::scope(|scope| {
        let mut threads = Vec::new();
        let mut result = Ok(());
        for mut worker in workers {
            let owner = &owner;
            if let Ok(thread) =
                std::thread::Builder::new().spawn_scoped(scope, move || worker.run(owner, stop))
            {
                threads.push(thread);
            } else {
                stop.store(true, Ordering::Relaxed);
                result = Err(error("E-RUN-056"));
                break;
            }
        }
        for thread in threads {
            let joined = thread.join().unwrap_or_else(|_| Err(error("E-RUN-056")));
            result = result.and(joined);
        }
        result
    })
}

fn t3_adapter(
    connections: &mut BTreeMap<String, Arc<Mutex<super::t3::Connection>>>,
    name: &str,
    instance: &config::Instance,
    queue_secret: &str,
) -> io::Result<opencode::DrivenAdapter> {
    if instance
        .version_pin
        .as_deref()
        .is_some_and(|pin| !super::t3::build_matches(pin))
    {
        return Err(error(super::t3::BUILD));
    }
    let target = instance
        .t3_target
        .clone()
        .ok_or_else(|| error("E-RUN-131"))?;
    let billing = instance.billing_mode().map_err(error)?;
    let connection = if let Some(connection) = connections.get(name) {
        Arc::clone(connection)
    } else {
        let key = instance
            .secret_env
            .as_deref()
            .ok_or_else(|| error("E-RUN-126"))?;
        if std::env::var(key).is_ok_and(|value| value == queue_secret) {
            return Err(error("E-RUN-126"));
        }
        let url = reqwest::Url::parse(&instance.url).map_err(|_redacted| error("E-RUN-131"))?;
        let connection = Arc::new(Mutex::new(
            super::t3::Connection::open(
                &url,
                key,
                instance.oauth_client_id_env.as_deref(),
                super::t3::Access::Operate,
            )
            .map_err(error)?,
        ));
        connections.insert(name.to_owned(), Arc::clone(&connection));
        connection
    };
    Ok(opencode::DrivenAdapter::Other(Box::new(
        super::t3::T3::new(name, connection, target, billing),
    )))
}

#[cfg(test)]
mod tests {
    use super::{config, t3_adapter, BTreeMap};
    use crate::runner::t3;

    fn assert_configured_build(pin: &str, expected: &str) {
        let instance: config::Instance =
            serde_yaml::from_str(&format!("url: 'http://127.0.0.1:1'\nversion_pin: '{pin}'"))
                .unwrap();
        let Err(error) = t3_adapter(&mut BTreeMap::new(), "fixture", &instance, "queue") else {
            panic!("a drive fixture without a target must not construct an adapter");
        };
        assert_eq!(error.to_string(), expected);
        assert!(!error.to_string().contains(pin));
    }

    #[test]
    fn configured_build_without_v_is_accepted() {
        assert_configured_build(t3::PINNED_BUILD, "E-RUN-131");
    }

    #[test]
    fn configured_build_with_one_v_is_accepted() {
        assert_configured_build(&format!("v{}", t3::PINNED_BUILD), "E-RUN-131");
    }

    #[test]
    fn configured_build_with_two_vs_is_refused() {
        assert_configured_build(&format!("vv{}", t3::PINNED_BUILD), t3::BUILD);
    }

    #[test]
    fn configured_build_canary_is_refused_without_disclosure() {
        assert_configured_build("pl112-drive-build-canary", t3::BUILD);
    }
}
