//! `hboard questions`: list and answer passed questions through the owner routes.

use hboard::cli::QuestionsAction;

use super::{exit_no_daemon, exit_no_daemon_err, read_ui_secret, stdout_println};

/// List passed questions, or answer one. Owner credentials only.
///
/// # Errors
///
/// Returns an error when the UI secret cannot be read. A down daemon exits 2.
/// A refused route exits 1.
pub(crate) async fn cmd_questions(
    action: QuestionsAction,
    url: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    let resolved = hboard::up::resolve_url(url)?;
    if !hboard::up::url_answers(&resolved) {
        exit_no_daemon(&resolved);
    }
    match action {
        QuestionsAction::List => list_questions(&resolved).await,
        QuestionsAction::Answer { id, answer } => answer_question(&resolved, &id, answer).await,
    }
}

async fn list_questions(url: &str) -> Result<(), Box<dyn std::error::Error>> {
    let secret = read_ui_secret()?;
    let client = reqwest::Client::new();
    let resp = match client
        .get(format!("{url}/v1/owner/questions"))
        .header(reqwest::header::COOKIE, format!("hboard_ui={secret}"))
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => exit_no_daemon_err(url, &err),
    };
    let status = resp.status();
    let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
    if !status.is_success() {
        refuse(&body);
    }
    let questions = body
        .get("questions")
        .cloned()
        .unwrap_or(serde_json::json!([]));
    stdout_println(format_args!(
        "{}",
        serde_json::to_string_pretty(&questions)?
    ));
    Ok(())
}

async fn answer_question(
    url: &str,
    id: &str,
    answer: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let text = if let Some(text) = answer {
        text
    } else {
        let mut line = String::new();
        std::io::Read::read_to_string(&mut std::io::stdin(), &mut line)?;
        if line.ends_with('\n') {
            line.pop();
        }
        if line.ends_with('\r') {
            line.pop();
        }
        line
    };
    if text.is_empty() {
        eprintln!("questions: bad_answer");
        std::process::exit(1);
    }
    let secret = read_ui_secret()?;
    let client = reqwest::Client::new();
    let resp = match client
        .post(format!("{url}/v1/owner/questions/answer"))
        .header(reqwest::header::COOKIE, format!("hboard_ui={secret}"))
        .json(&serde_json::json!({ "question_id": id, "answer": text }))
        .send()
        .await
    {
        Ok(resp) => resp,
        Err(err) => exit_no_daemon_err(url, &err),
    };
    let status = resp.status();
    let body: serde_json::Value = resp.json().await.unwrap_or(serde_json::Value::Null);
    if !status.is_success() {
        refuse(&body);
    }
    let state = body
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("answered");
    stdout_println(format_args!("{id} {state}"));
    Ok(())
}

fn refuse(body: &serde_json::Value) -> ! {
    let code = body
        .get("error")
        .and_then(|err| err.get("code"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("error");
    eprintln!("questions: {code}");
    std::process::exit(1);
}
