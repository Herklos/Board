use std::cell::RefCell;
use std::io;
use std::time::Duration;

use super::super::{
    Adapter, Capabilities, Clock, Event, Failure, QueueKey, QueueSource, RoleRunner, SessionRef,
    StartSpec, Status,
};
use super::{Deferral, OpenCode, CAPACITY, TOKEN_LIMIT};

/// Keep `OpenCode` admission out of the generic role's failure and quota accounting.
pub(in crate::runner) enum DrivenAdapter {
    Other(Box<dyn Adapter + Send>),
    OpenCode(Box<OpenCode>),
}

impl DrivenAdapter {
    pub(in crate::runner) fn as_mut(&mut self) -> &mut dyn Adapter {
        match self {
            Self::Other(adapter) => adapter.as_mut(),
            Self::OpenCode(adapter) => adapter.as_mut(),
        }
    }

    pub(in crate::runner) fn maintain(&mut self) {
        if let Self::OpenCode(adapter) = self {
            adapter.maintain();
        }
    }

    pub(in crate::runner) fn declaration(
        &mut self,
    ) -> Option<(&'static str, Option<&'static str>)> {
        let Self::OpenCode(adapter) = self else {
            return None;
        };
        let Some(server) = &mut adapter.server else {
            return Some(("down", None));
        };
        if let Some(child) = &mut server.child {
            match child.try_wait() {
                Ok(None) => {}
                Ok(Some(_)) => return Some(("down", None)),
                Err(_) => return None,
            }
        } else if server.stream.is_none() {
            // A recovered server has no child handle; disconnection is not
            // proof that its process has stopped.
            return None;
        }
        Some((
            if adapter.session.is_some() {
                "up"
            } else {
                "idle"
            },
            server.verified_version.then_some(super::VERSION),
        ))
    }

    pub(in crate::runner) fn tick(
        &mut self,
        role: &mut RoleRunner,
        queue: &mut impl QueueSource,
        clock: &impl Clock,
        stopping: impl Fn() -> io::Result<bool>,
        wait: Duration,
    ) -> io::Result<Option<Event>> {
        match self {
            Self::Other(adapter) => role.tick_until(adapter.as_mut(), queue, clock, stopping, wait),
            Self::OpenCode(adapter) => {
                let shared = RefCell::new(adapter.as_mut());
                let mut gated = GatedQueue {
                    queue,
                    adapter: &shared,
                };
                let result = role.tick_until(&mut View(&shared), &mut gated, clock, stopping, wait);
                // A stop request or role refusal can prevent start after admission.
                shared.into_inner().reserved = None;
                result
            }
        }
    }
}

struct GatedQueue<'a, 'adapter, Q> {
    queue: &'a mut Q,
    adapter: &'a RefCell<&'adapter mut OpenCode>,
}

impl<Q: QueueSource> GatedQueue<'_, '_, Q> {
    fn offer(&mut self, key: &QueueKey, wait: Duration, repeat: bool) -> Result<u64, Failure> {
        // A deferred offer has already moved the queue cursor. Recheck even
        // when the daemon's snapshot has not changed.
        let count = if repeat || self.adapter.borrow().deferred.is_some() {
            self.queue.reoffer(key, wait)?
        } else {
            self.queue.claimable(key, wait)?
        };
        let mut adapter = self.adapter.borrow_mut();
        if count == 0 {
            adapter.deferred = None;
            return Ok(0);
        }
        match adapter.check_budget() {
            Err(TOKEN_LIMIT) => {
                if adapter.deferred != Some(Deferral::Budget) {
                    adapter.log("E-RUN-140 OpenCode daily token limit blocks start");
                    adapter.deferred = Some(Deferral::Budget);
                }
                return Ok(0);
            }
            Err(failure) => return Err(failure),
            Ok(()) => {}
        }
        match adapter.reserve() {
            Ok(()) => {
                adapter.deferred = None;
                Ok(count)
            }
            Err(CAPACITY) => Ok(0),
            Err(failure) => Err(failure),
        }
    }
}

impl<Q: QueueSource> QueueSource for GatedQueue<'_, '_, Q> {
    fn claimable(&mut self, key: &QueueKey, wait: Duration) -> Result<u64, Failure> {
        self.offer(key, wait, false)
    }

    fn reoffer(&mut self, key: &QueueKey, wait: Duration) -> Result<u64, Failure> {
        self.offer(key, wait, true)
    }
}

// The role polls and starts sequentially. Both views borrow the same adapter
// only for the duration of their individual callbacks.
struct View<'a, 'adapter>(&'a RefCell<&'adapter mut OpenCode>);

impl Adapter for View<'_, '_> {
    fn server_endpoint(&self) -> Option<(u32, u16)> {
        self.0.borrow().server_endpoint()
    }

    fn id(&self) -> &'static str {
        "opencode"
    }

    fn capabilities(&self) -> Capabilities {
        self.0.borrow().capabilities()
    }

    fn start(&mut self, spec: StartSpec<'_>) -> Result<SessionRef, Failure> {
        self.0.borrow_mut().start(spec)
    }

    fn status(&mut self, session: &SessionRef) -> Result<Status, Failure> {
        self.0.borrow_mut().status(session)
    }

    fn interrupt(&mut self, session: &SessionRef) -> Result<(), Failure> {
        self.0.borrow_mut().interrupt(session)
    }

    fn stop(&mut self, session: &SessionRef) -> Result<(), Failure> {
        self.0.borrow_mut().stop(session)
    }
}
