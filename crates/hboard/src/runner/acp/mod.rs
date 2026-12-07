//! ACP v1 stdio client. The only peer in this milestone is the scripted fixture.

mod client;

use std::io::{self, BufRead};

pub(in crate::runner) use client::{default_env, Agent};

const MAX_FRAME: usize = 1024 * 1024;

pub(super) fn read_frame(reader: &mut impl BufRead) -> io::Result<serde_json::Value> {
    let mut frame = Vec::new();
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "ACP stream ended before a complete frame",
            ));
        }
        let newline = chunk.iter().position(|byte| *byte == b'\n');
        let count = newline.unwrap_or(chunk.len());
        if count > MAX_FRAME - frame.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "ACP frame exceeds the size limit",
            ));
        }
        frame.extend(chunk.iter().take(count).copied());
        reader.consume(count + usize::from(newline.is_some()));
        if newline.is_some() {
            return serde_json::from_slice(&frame).map_err(|_parse_error| {
                io::Error::new(io::ErrorKind::InvalidData, "invalid ACP JSON frame")
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Adapter, Failure, StartSpec, Status};
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    #[test]
    fn bounded_frames() {
        let mut input = &b"{}\n[]\ninvalid\n{}"[..];
        assert_eq!(read_frame(&mut input).unwrap(), serde_json::json!({}));
        assert_eq!(read_frame(&mut input).unwrap(), serde_json::json!([]));
        assert_eq!(
            read_frame(&mut input).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            read_frame(&mut input).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        let oversized = vec![b' '; MAX_FRAME + 1];
        assert_eq!(
            read_frame(&mut oversized.as_slice()).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
    }

    fn python() -> PathBuf {
        let output = std::process::Command::new("/usr/bin/python3")
            .args(["-c", "import sys; print(sys.executable)"])
            .output()
            .unwrap();
        PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
    }

    fn fixture_script() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("acp-fixture-{}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("fixture.py");
        std::fs::write(&path, include_str!("fixture.py")).unwrap();
        path
    }

    fn agent(args: Vec<String>, tokens: Option<u64>) -> Agent {
        agent_with(args, tokens, "fixture-token")
    }

    fn agent_with(args: Vec<String>, tokens: Option<u64>, mcp_token: &str) -> Agent {
        Agent::new(
            python(),
            args,
            super::super::Billing::Local,
            600,
            tokens,
            "hboard".into(),
            None,
            "http://127.0.0.1:1".into(),
            "fixture".into(),
            super::default_env(),
        )
        .with_supplied_token(mcp_token.into())
    }

    fn write_fixture(dir: &Path) -> PathBuf {
        let fixture = dir.join("fixture.py");
        std::fs::write(&fixture, include_str!("fixture.py")).unwrap();
        fixture
    }

    fn spec(cwd: &Path) -> StartSpec<'_> {
        StartSpec {
            role: "builder",
            project: "fixture",
            cwd,
            harness: "acp",
            initial_text: "work",
        }
    }

    #[test]
    fn scripted_turn_denies_permission_and_reaps() {
        let root = std::env::temp_dir().join(format!("acp-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let env_out = root.join("env");
        let fixture = write_fixture(&root);
        let mut agent = agent(
            vec![
                fixture.display().to_string(),
                "--env-out".into(),
                env_out.display().to_string(),
                "--usage".into(),
                "4".into(),
            ],
            Some(3),
        );
        std::env::set_var("HBOARD_TOKEN", "canary-not-for-the-child");
        let session = agent.start(spec(&root)).unwrap();
        std::env::remove_var("HBOARD_TOKEN");
        let status = agent.status(&session).unwrap();
        assert!(matches!(status, Status::Failed(Failure::Acp("E-RUN-146"))));
        let names = std::fs::read_to_string(&env_out).unwrap();
        let allowed = [
            "PATH",
            "HOME",
            "LANG",
            "TERM",
            "LC_CTYPE",
            "__CF_USER_TEXT_ENCODING",
        ];
        assert!(
            names.lines().all(|line| allowed.contains(&line)),
            "{names} from {}",
            python().display()
        );
        assert!(names.lines().any(|line| line == "PATH"));
        assert!(names.lines().any(|line| line == "HOME"));
        assert!(!names.contains("HBOARD_TOKEN"));
        let pid = agent.child_id().unwrap();
        agent.stop(&session).unwrap();
        let listed = std::process::Command::new("/bin/ps")
            .args(["-p", &pid.to_string()])
            .status()
            .unwrap();
        assert!(!listed.success());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn usage_updates_measure_context_without_accumulating() {
        let fixture = fixture_script();
        let mut agent = agent(
            vec![
                fixture.display().to_string(),
                "--usage".into(),
                "2".into(),
                "--usage".into(),
                "4".into(),
                "--usage".into(),
                "6".into(),
            ],
            Some(7),
        );
        let root = std::env::temp_dir().join(format!("acp-usage-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let session = agent.start(spec(&root)).unwrap();
        assert!(matches!(agent.status(&session).unwrap(), Status::Done));
        agent.stop(&session).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unlisted_variables_do_not_reach_the_child() {
        let root = std::env::temp_dir().join(format!("acp-env-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let env_out = root.join("env");
        let fixture = fixture_script();
        let marker = format!("ACP_UNLISTED_{}", rand::random::<u64>());
        std::env::set_var(&marker, "present");
        let mut agent = Agent::new(
            python(),
            vec![
                fixture.display().to_string(),
                "--env-out".into(),
                env_out.display().to_string(),
            ],
            super::super::Billing::Local,
            600,
            None,
            "hboard".into(),
            None,
            "http://127.0.0.1:1".into(),
            "fixture".into(),
            vec!["PATH".into()],
        )
        .with_supplied_token("fixture-token".into());
        let session = agent.start(spec(&root)).unwrap();
        let names = std::fs::read_to_string(&env_out).unwrap();
        std::env::remove_var(&marker);
        assert!(names.lines().any(|line| line == "PATH"));
        assert!(!names.lines().any(|line| line == "HOME"));
        assert!(!names.lines().any(|line| line == marker));
        agent.stop(&session).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn session_new_keeps_the_canary_out_of_acp_and_removes_the_file() {
        let root = std::env::temp_dir().join(format!("acp-mcp-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let session_out = root.join("session");
        let fixture = fixture_script();
        let canary = format!("canary-{}", rand::random::<u64>());
        let mut agent = agent_with(
            vec![
                fixture.display().to_string(),
                "--session-out".into(),
                session_out.display().to_string(),
            ],
            None,
            &canary,
        );
        let session = agent.start(spec(&root)).unwrap();
        let file = agent.credential_file().unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        let parent_mode = std::fs::metadata(file.parent().unwrap())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(parent_mode, 0o700);
        let stored = std::fs::read_to_string(&file).unwrap();
        let recorded = std::fs::read_to_string(&session_out).unwrap();
        assert_eq!(stored.matches(&canary).count(), 1);
        assert_eq!(recorded.matches(&canary).count(), 0);
        agent.stop(&session).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn stop_reaps_the_grandchild() {
        let root = std::env::temp_dir().join(format!("acp-group-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let pids = root.join("pids");
        let fixture = fixture_script();
        let mut agent = agent(
            vec![
                fixture.display().to_string(),
                "--grandchild".into(),
                pids.display().to_string(),
            ],
            None,
        );
        let session = agent.start(spec(&root)).unwrap();
        let text = std::fs::read_to_string(&pids).unwrap();
        let ids: Vec<u32> = text.lines().map(|line| line.parse().unwrap()).collect();
        assert_eq!(ids.len(), 2);
        agent.stop(&session).unwrap();
        for id in ids {
            // A signalled process may linger as a zombie when its new parent does
            // not reap orphans (for example a container init). That is dead.
            let listed = std::process::Command::new("/bin/ps")
                .args(["-o", "stat=", "-p", &id.to_string()])
                .output()
                .unwrap();
            let state = String::from_utf8(listed.stdout).unwrap();
            assert!(
                state.trim().is_empty() || state.trim().starts_with('Z'),
                "pid {id} still running: {state}"
            );
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn cancel_ends_the_turn_locally() {
        let root = std::env::temp_dir().join(format!("acp-cancel-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let fixture = write_fixture(&root);
        let mut agent = agent(
            vec![fixture.display().to_string(), "--wait-cancel".into()],
            None,
        );
        let session = agent.start(spec(&root)).unwrap();
        assert!(matches!(agent.status(&session).unwrap(), Status::Working));
        agent.interrupt(&session).unwrap();
        let mut status = agent.status(&session).unwrap();
        for _ in 0..10 {
            if matches!(status, Status::Failed(Failure::Acp("E-RUN-144"))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            status = agent.status(&session).unwrap();
        }
        assert!(matches!(status, Status::Failed(Failure::Acp("E-RUN-144"))));
        agent.stop(&session).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unanswered_initialize_times_out() {
        let root = std::env::temp_dir().join(format!("acp-hang-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let fixture = write_fixture(&root);
        let error = Agent::probe(&python(), &[fixture.display().to_string(), "--hang".into()]);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(error, Err(Failure::Acp("E-RUN-142")));
    }

    fn env_agent(args: Vec<String>, token_env: Option<String>) -> Agent {
        Agent::new(
            python(),
            args,
            super::super::Billing::Local,
            600,
            None,
            "hboard".into(),
            token_env,
            "http://127.0.0.1:1".into(),
            "fixture".into(),
            super::default_env(),
        )
    }

    #[test]
    fn mcp_file_receives_the_role_token_not_the_queue_token() {
        let root = std::env::temp_dir().join(format!("acp-role-token-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let session_out = root.join("session");
        let env_out = root.join("env");
        let forbidden = root.join("forbidden");
        let fixture = fixture_script();
        let queue = format!("{:032x}", rand::random::<u128>());
        let role_token = format!("{:032x}", rand::random::<u128>());
        let variable = format!("HBOARD_ROLE_{}", rand::random::<u64>());
        std::fs::write(&forbidden, &queue).unwrap();
        std::env::set_var(&variable, &role_token);
        std::env::set_var("HBOARD_QUEUE_CANARY", &queue);
        let mut agent = env_agent(
            vec![
                fixture.display().to_string(),
                "--session-out".into(),
                session_out.display().to_string(),
                "--env-out".into(),
                env_out.display().to_string(),
                "--forbidden-file".into(),
                forbidden.display().to_string(),
            ],
            Some(variable.clone()),
        );
        let session = agent.start(spec(&root)).unwrap();
        let file = agent.credential_file().unwrap();
        let stored = std::fs::read_to_string(&file).unwrap();
        let recorded = std::fs::read_to_string(&session_out).unwrap();
        let names = std::fs::read_to_string(&env_out).unwrap();
        let hit = std::fs::read_to_string(format!("{}.hit", forbidden.display())).unwrap();
        let role_in_file = stored.matches(&role_token).count();
        let queue_in_file = stored.matches(&queue).count();
        let role_in_session = recorded.matches(&role_token).count();
        let queue_in_session = recorded.matches(&queue).count();
        std::env::remove_var(&variable);
        std::env::remove_var("HBOARD_QUEUE_CANARY");
        agent.stop(&session).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(role_in_file, 1);
        assert_eq!(queue_in_file, 0);
        assert_eq!(role_in_session, 0);
        assert_eq!(queue_in_session, 0);
        assert_eq!(hit.trim(), "0");
        assert!(!names
            .lines()
            .any(|line| line == variable || line == "HBOARD_QUEUE_CANARY"));
    }

    #[test]
    fn missing_agent_token_refuses_before_the_child_starts() {
        let root = std::env::temp_dir().join(format!("acp-no-token-{}", rand::random::<u64>()));
        std::fs::create_dir(&root).unwrap();
        let variable = format!("HBOARD_ROLE_MISSING_{}", rand::random::<u64>());
        std::env::remove_var(&variable);
        let mut agent = env_agent(
            vec![fixture_script().display().to_string()],
            Some(variable.clone()),
        );
        let error = agent.start(spec(&root));
        std::fs::remove_dir_all(&root).unwrap();
        assert!(matches!(error, Err(Failure::Acp("E-RUN-149"))));
        let text = agent.refusal().unwrap_or_default().to_owned();
        assert!(text.contains("builder"), "{text}");
        assert!(text.contains(&variable), "{text}");
        assert!(agent.child_id().is_none());
    }
}
