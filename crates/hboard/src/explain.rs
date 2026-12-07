//! `hboard explain <CODE>` reads the reference embedded at compile time.

/// `docs/CONFIG_ERRORS.md` as shipped inside the binary.
pub const CONFIG_ERRORS: &str = include_str!("../../../docs/CONFIG_ERRORS.md");

/// One row of the error reference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Stable code, such as `E-CFG-043`.
    pub code: String,
    /// What the code means.
    pub meaning: String,
    /// What to do next, when the row has a third column.
    pub next: String,
}

/// Look up one code. Matching ignores case.
#[must_use]
pub fn lookup(code: &str) -> Option<Entry> {
    let wanted = code.trim();
    entries().find(|entry| entry.code.eq_ignore_ascii_case(wanted))
}

/// Every code in the embedded reference, in document order.
pub fn entries() -> impl Iterator<Item = Entry> {
    CONFIG_ERRORS.lines().filter_map(parse_row)
}

fn parse_row(line: &str) -> Option<Entry> {
    let mut cells = line
        .trim()
        .trim_matches('|')
        .split('|')
        .map(str::trim);
    let code = cells.next()?.trim_matches('`');
    if !is_code(code) {
        return None;
    }
    let meaning = cells.next().unwrap_or_default();
    let next = cells.next().unwrap_or_default();
    Some(Entry {
        code: code.to_string(),
        meaning: meaning.to_string(),
        next: next.to_string(),
    })
}

fn is_code(code: &str) -> bool {
    let Some(rest) = code.strip_prefix("E-") else {
        return false;
    };
    let mut parts = rest.split('-');
    let prefix = parts.next().unwrap_or("");
    let digits = parts.next().unwrap_or("");
    parts.next().is_none()
        && !prefix.is_empty()
        && prefix.bytes().all(|b| b.is_ascii_uppercase())
        && !digits.is_empty()
        && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Subject text for a doctor line: a bare code gains its meaning and object.
#[must_use]
pub fn doctor_subject(subject: &str) -> String {
    let code = subject.split([' ', ':']).next().unwrap_or(subject);
    if subject != code {
        return subject.to_string();
    }
    let Some(entry) = lookup(code) else {
        return subject.to_string();
    };
    let object = match code {
        "E-RUN-007" => " (.hboard/roles.yaml)",
        "E-RUN-001" => " (runner.yaml)",
        _ => "",
    };
    format!("{code}: {}{object}", entry.meaning)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reference_code_is_findable() {
        let mut seen = 0;
        for line in CONFIG_ERRORS.lines() {
            let Some(row) = line.trim().strip_prefix('|') else {
                continue;
            };
            let mut cells = row.split('|').map(str::trim);
            let code = cells.next().unwrap().trim_matches('`');
            if !code.starts_with("E-") {
                continue;
            }
            let found = lookup(code).unwrap();
            assert_eq!(found.meaning, cells.next().unwrap(), "{code}");
            assert_eq!(found.next, cells.next().unwrap_or_default(), "{code}");
            seen += 1;
        }
        assert!(seen > 30, "expected the reference to list codes");
    }

    #[test]
    fn explain_finds_a_config_code_and_its_next_step() {
        let entry = lookup("E-CFG-043").unwrap();
        assert!(entry.meaning.contains("listen_all_interfaces"));
        assert_ne!(entry.next, "");
    }

    #[test]
    fn bare_doctor_code_gains_its_message_and_object() {
        let text = doctor_subject("E-RUN-007");
        assert!(text.contains("role declaration"));
        assert!(text.contains(".hboard/roles.yaml"));
        assert_eq!(doctor_subject("E-RUN-134: pairing"), "E-RUN-134: pairing");
    }
}
