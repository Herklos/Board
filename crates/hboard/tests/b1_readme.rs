#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "integration tests use panics as assertions"
)]
//! B1: README truth. Every fenced command line starting with `hboard ` in
//! README.md and docs/*.md must parse with the real clap definition
//! (placeholders <...> replaced by x, comments stripped, quotes honoured).
//! Check repository paths in backticks and document-relative app README links.

use clap::Parser;
use hboard::cli::Cli;
use std::path::PathBuf;

fn repo_root() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn doc_files() -> Vec<PathBuf> {
    let mut v = vec![
        repo_root().join("README.md"),
        repo_root().join("app/README.md"),
    ];
    for e in std::fs::read_dir(repo_root().join("docs")).unwrap() {
        let p = e.unwrap().path();
        if p.extension().is_some_and(|x| x == "md") {
            // Verbatim order documents (*_ORDER*.md) are saved as received and
            // cannot be edited to satisfy path checks; they name files that
            // later items create (app/docs/UI.md, docs/OVERNIGHT_REPORT_2.md)
            // plus shorthand names (verify.sh). Skip them here (DN-11/DN-16).
            if p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.contains("_ORDER"))
            {
                continue;
            }
            v.push(p);
        }
    }
    v.sort();
    v
}

/// Split a command line on whitespace, honouring single/double quotes.
fn shell_words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for c in line.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c.is_whitespace() => {
                if !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
            }
            Some(_) | None => cur.push(c),
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

/// Fenced lines that are hboard commands, cleaned for parsing.
fn hboard_commands(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_fence = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence && t.starts_with("hboard ") {
            // strip trailing comment, replace <...> placeholders
            let no_comment = t.split(" #").next().unwrap_or(t);
            let mut s = String::new();
            let mut chars = no_comment.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '<' {
                    for c2 in chars.by_ref() {
                        if c2 == '>' {
                            break;
                        }
                    }
                    s.push('x');
                } else {
                    s.push(c);
                }
            }
            out.push(s);
        }
    }
    out
}

#[test]
fn readme_commands_parse() {
    let mut checked = 0;
    for f in doc_files() {
        let text = std::fs::read_to_string(&f).unwrap();
        for cmd in hboard_commands(&text) {
            let words = shell_words(&cmd);
            assert!(
                !words.is_empty() && words.first().expect("in range") == "hboard",
                "not a hboard command: {cmd}"
            );
            match Cli::try_parse_from(&words) {
                Ok(_) => {}
                // --version / --help exit "successfully" via a display error
                Err(e)
                    if e.kind() == clap::error::ErrorKind::DisplayVersion
                        || e.kind() == clap::error::ErrorKind::DisplayHelp => {}
                Err(e) => panic!(
                    "command in {} does not parse: {:?}\nerror: {}",
                    f.display(),
                    cmd,
                    e
                ),
            }
            checked += 1;
        }
    }
    assert!(
        checked >= 10,
        "only {checked} hboard commands found in docs"
    );
}

#[test]
fn readme_has_no_stale_claims() {
    let text = std::fs::read_to_string(repo_root().join("README.md")).unwrap();
    assert!(
        !text.contains("Known bug"),
        "README.md still contains a 'Known bug' block"
    );
    assert!(
        !text.contains("not built yet"),
        "README.md still claims a shipped feature is 'not built yet'"
    );
}

#[test]
fn docs_paths_exist() {
    let mut checked = 0;
    for f in doc_files() {
        let is_app_readme = f == repo_root().join("app/README.md");
        let base = if is_app_readme {
            f.parent().unwrap().to_path_buf()
        } else {
            repo_root()
        };
        let text = std::fs::read_to_string(&f).unwrap();
        let mut rest = text.as_str();
        while let Some(i) = rest.find('`') {
            let after = rest.get(i + 1..).expect("in range");
            match after.find('`') {
                Some(j) => {
                    let raw = after.get(..j).expect("in range");
                    // allow a shell prefix inside the backticks: `bash scripts/demo.sh`
                    let tok = raw
                        .strip_prefix("bash ")
                        .or_else(|| raw.strip_prefix("fish "))
                        .or_else(|| raw.strip_prefix("sh "))
                        .unwrap_or(raw);
                    let is_path = ["md", "sh", "fish", "yaml"]
                        .iter()
                        .any(|e| tok.ends_with(&format!(".{e}")))
                        || is_app_readme
                            && !tok.contains(char::is_whitespace)
                            && (tok.contains('/')
                                || std::path::Path::new(tok)
                                    .extension()
                                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rs")));
                    let is_relative = !tok.starts_with('/')
                        && !tok.starts_with('~')
                        && !tok.starts_with('$')
                        && !tok.contains("://")
                        && !tok.contains('<')
                        && !tok.contains('*')
                        && !tok.contains('>');
                    if is_path && is_relative {
                        assert!(
                            base.join(tok).exists(),
                            "path in {} does not exist: {}",
                            f.display(),
                            tok
                        );
                        checked += 1;
                    }
                    rest = after.get(j + 1..).expect("in range");
                }
                None => break,
            }
        }
    }
    assert!(checked >= 5, "only {checked} doc paths checked");
}

#[test]
fn app_readme_relative_links_exist() {
    let f = repo_root().join("app/README.md");
    let text = std::fs::read_to_string(&f).unwrap();
    let mut checked = 0;
    for (line, text) in text.lines().enumerate() {
        for destination in text.split("](").skip(1) {
            let Some((destination, _)) = destination.split_once(')') else {
                continue;
            };
            let target = destination
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .trim_matches(['<', '>']);
            let path = target.split(['#', '?']).next().unwrap_or_default();
            if path.is_empty() || path.starts_with('/') || path.contains(':') {
                continue;
            }
            assert!(
                f.parent().unwrap().join(path).exists(),
                "{}:{} links to a missing path: {path}",
                f.display(),
                line + 1
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "no relative links checked in app/README.md");
}
