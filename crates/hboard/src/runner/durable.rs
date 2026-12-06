use serde::{Deserialize, Serialize};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub(super) fn directory(path: &Path) -> io::Result<()> {
    match std::fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
        Err(error) => return Err(error),
    }
    let meta = std::fs::symlink_metadata(path)?;
    if meta.is_dir() && meta.permissions().mode() & 0o777 == 0o700 {
        Ok(())
    } else {
        Err(io::Error::other("E-RUN-100"))
    }
}

pub(super) fn atomic(path: &Path, body: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(format!("{:016x}.tmp", rand::random::<u64>()));
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temp)?;
    let result = file
        .write_all(body)
        .and_then(|()| file.set_permissions(std::fs::Permissions::from_mode(0o600)))
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&temp, path));
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Counts {
    pub day: u64,
    pub starts: u64,
    pub failures: u64,
    pub retry_at: u64,
    pub last_start: u64,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub(super) enum Phase {
    Starting,
    Started {
        session: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        server: Option<(u32, u16)>,
    },
    Ended {
        outcome: Outcome,
    },
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Outcome {
    Done,
    Failed,
    Stopped,
    Unknown,
    Lost,
}

#[derive(Debug, Deserialize, Serialize)]
pub(super) struct Intent {
    version: u32,
    pub id: u64,
    pub at: u64,
    pub counts: Counts,
    #[serde(flatten)]
    pub phase: Phase,
}

#[derive(Debug)]
pub(super) struct Store {
    path: PathBuf,
    pub intent: Option<Intent>,
}

impl Store {
    pub(super) fn load(path: PathBuf) -> io::Result<Self> {
        let refused = || io::Error::other("E-RUN-101");
        let intent = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && meta.permissions().mode() & 0o777 == 0o600 => {
                let body = std::fs::read(&path).map_err(|_redacted| refused())?;
                let parsed: Intent =
                    serde_json::from_slice(&body).map_err(|_redacted| refused())?;
                if parsed.version != 1 {
                    return Err(refused());
                }
                Some(parsed)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            _ => return Err(refused()),
        };
        Ok(Self { path, intent })
    }

    pub(super) fn start(&mut self, at: u64, counts: Counts) -> io::Result<()> {
        self.intent = Some(Intent {
            version: 1,
            id: rand::random(),
            at,
            counts,
            phase: Phase::Starting,
        });
        self.save()
    }

    pub(super) fn update(&mut self, phase: Phase, counts: Counts) -> io::Result<()> {
        if let Some(intent) = &mut self.intent {
            intent.phase = phase;
            intent.counts = counts;
            self.save()?;
        }
        Ok(())
    }

    fn save(&self) -> io::Result<()> {
        let refused = || io::Error::other("E-RUN-102");
        let bytes = serde_json::to_vec(&self.intent).map_err(|_redacted| refused())?;
        atomic(&self.path, &bytes).map_err(|_redacted| refused())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("pl117-{:016x}", rand::random::<u64>()));
            directory(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn starting_round_trips_with_quota_and_private_modes() {
        let temp = Temp::new();
        let dir = temp.0.join("intents");
        directory(&dir).unwrap();
        let path = dir.join("fake.worker.json");
        let mut store = Store::load(path.clone()).unwrap();
        store
            .start(
                86_401,
                Counts {
                    day: 1,
                    starts: 3,
                    last_start: 86_401,
                    ..Counts::default()
                },
            )
            .unwrap();
        let intent = Store::load(path.clone()).unwrap().intent.unwrap();
        assert!(matches!(intent.phase, Phase::Starting));
        assert_eq!(intent.counts.starts, 3);
        assert_eq!(intent.counts.last_start, 86_401);
        assert_eq!(
            std::fs::metadata(dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn malformed_counter_record_is_not_reset() {
        let temp = Temp::new();
        let path = temp.0.join("counter.json");
        atomic(&path, b"broken").unwrap();
        assert_eq!(
            Store::load(path.clone()).unwrap_err().to_string(),
            "E-RUN-101"
        );
        assert_eq!(std::fs::read(path).unwrap(), b"broken");
    }
}
