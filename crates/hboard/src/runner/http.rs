use super::{Failure, QueueKey, QueueSource};
use serde::Deserialize;
use std::time::{Duration, Instant};

/// Read-only HTTP source, with one version cursor per configured role.
pub struct HttpQueue {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
    url: reqwest::Url,
    token: String,
    version: Option<String>,
    retry_at: Option<Instant>,
    delay: Duration,
}

#[derive(Deserialize)]
struct Snapshot {
    count: u64,
    version: String,
}

impl std::fmt::Debug for HttpQueue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("HttpQueue").finish_non_exhaustive()
    }
}

impl HttpQueue {
    /// Build a source for the validated origin and environment credential.
    ///
    /// # Errors
    /// Returns a sanitized initialization code.
    pub fn new(origin: &reqwest::Url, token: String) -> std::io::Result<Self> {
        let error = || std::io::Error::other("E-RUN-012");
        Ok(Self {
            runtime: tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|_redacted| error())?,
            client: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .no_proxy()
                .connect_timeout(Duration::from_secs(3))
                .build()
                .map_err(|_redacted| error())?,
            url: origin
                .join("/v1/runner/queue")
                .map_err(|_redacted| error())?,
            token,
            version: None,
            retry_at: None,
            delay: Duration::from_secs(1),
        })
    }

    async fn poll(&self, key: &QueueKey, wait: u64) -> Result<Snapshot, Failure> {
        let mut url = self.url.clone();
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("project", &key.project)
                .append_pair("role", &key.role)
                .append_pair("team", &key.team)
                .append_pair("domains", &key.domains.join(","))
                .append_pair("harness", &key.harness)
                .append_pair("model_family", &key.model_family)
                .append_pair("wait", &wait.to_string());
            if let Some(version) = &self.version {
                query.append_pair("since", version);
            }
        }
        let response = self
            .client
            .get(url)
            .bearer_auth(&self.token)
            .timeout(Duration::from_secs(wait + 5))
            .send()
            .await
            .map_err(|_redacted| Failure::Unavailable)?;
        match response.status().as_u16() {
            200 => response
                .json()
                .await
                .map_err(|_redacted| Failure::Unavailable),
            401 => Err(Failure::Unauthorized),
            403 => {
                let body = response
                    .json::<serde_json::Value>()
                    .await
                    .unwrap_or_default();
                let code = body
                    .get("error")
                    .and_then(|error| error.get("code"))
                    .and_then(serde_json::Value::as_str);
                Err(match code {
                    Some("runner_scope") => Failure::RunnerScope,
                    Some("domain_not_held") => Failure::DomainNotHeld,
                    _ => Failure::Forbidden,
                })
            }
            429 | 500..=599 => Err(Failure::Unavailable),
            _ => Err(Failure::Rejected),
        }
    }
    fn offer(&mut self, key: &QueueKey, wait: Duration, repeat: bool) -> Result<u64, Failure> {
        let wait_seconds = wait.as_secs().min(60);
        let started = Instant::now();
        if let Some(retry_at) = self.retry_at {
            if wait.is_zero() && retry_at > started {
                return Err(Failure::Unavailable);
            }
            std::thread::sleep(retry_at.saturating_duration_since(started));
        }
        match self.runtime.block_on(self.poll(key, wait_seconds)) {
            Ok(snapshot) => {
                self.retry_at = None;
                self.delay = Duration::from_secs(1);
                let changed = self.version.as_ref() != Some(&snapshot.version);
                self.version = Some(snapshot.version);
                if !changed && !repeat {
                    std::thread::sleep(
                        Duration::from_secs(wait_seconds).saturating_sub(started.elapsed()),
                    );
                    return Ok(0);
                }
                Ok(snapshot.count)
            }
            Err(reason) => {
                if matches!(reason, Failure::Unavailable) {
                    self.retry_at = Some(Instant::now() + self.delay);
                    self.delay = (self.delay * 2).min(Duration::from_secs(30));
                }
                Err(reason)
            }
        }
    }
}

impl QueueSource for HttpQueue {
    fn claimable(&mut self, key: &QueueKey, wait: Duration) -> Result<u64, Failure> {
        self.offer(key, wait, false)
    }

    fn reoffer(&mut self, key: &QueueKey, wait: Duration) -> Result<u64, Failure> {
        self.offer(key, wait, true)
    }
}
