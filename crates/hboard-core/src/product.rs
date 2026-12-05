//! Product documents: kinds, decision status, token checks, and export.

use serde_json::{Map, Number, Value};

use crate::store::{Record, Store, StoreError};

/// Workflow `applies_to` value that matches every product kind.
pub const PRODUCT_APPLIES: &str = "product";

/// Guard names evaluated on a product draft.
pub const PRODUCT_GUARDS: &[&str] = &[
    "schema_valid",
    "references_resolve",
    "tokens_valid",
    "contrast_ok",
    "no_orphan_tokens",
];

const COLOR_ROLES: &[&str] = &["background", "surface", "text", "accent", "danger"];

/// Why a product check failed. `code` is stable and is not a `guard_failed:` hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductError {
    /// Stable refusal code.
    pub code: String,
    /// The rule the caller shows.
    pub rule: String,
    /// What the caller should do next.
    pub next: String,
}

impl ProductError {
    fn new(code: &str, rule: impl Into<String>, next: &str) -> Self {
        ProductError {
            code: code.to_string(),
            rule: rule.into(),
            next: next.to_string(),
        }
    }
}

/// Whether `kind` is one of the five product documents.
#[must_use]
pub fn is_product_kind(kind: &str) -> bool {
    matches!(
        kind,
        "vision" | "persona" | "design" | "experience" | "decision" | "goal" | "memory"
    )
}

/// `applies_to: product` matches every product kind. Every other value is exact.
#[must_use]
pub fn workflow_matches(applies_to: &str, kind: &str) -> bool {
    if applies_to == PRODUCT_APPLIES {
        is_product_kind(kind)
    } else {
        applies_to == kind
    }
}

/// Map a stored decision onto `proposed`, `accepted`, or `superseded`.
///
/// A `fields.status` of one of those three words wins. Otherwise a record
/// status of `approved` or `done` is `accepted`, and every other row is
/// `proposed`. Planner rows that only store `title`, `criterion`, and `cited`
/// therefore stay `proposed` until a person approves them.
#[must_use]
pub fn mapped_decision_status(record_status: &str, fields: &Value) -> &'static str {
    match fields.get("status").and_then(Value::as_str) {
        Some("proposed") => "proposed",
        Some("accepted") => "accepted",
        Some("superseded") => "superseded",
        Some(_) | None => {
            if record_status == "approved" || record_status == "done" {
                "accepted"
            } else {
                "proposed"
            }
        }
    }
}

/// Why an in-place edit of this decision is refused.
///
/// Accepted and superseded decisions stay readable. A change is a new decision
/// whose `supersedes` names this id.
#[must_use]
pub fn decision_edit_block(record: &Record) -> Option<&'static str> {
    if record.kind != "decision" {
        return None;
    }
    let fields = serde_json::from_str(&record.fields_json).unwrap_or(Value::Null);
    match mapped_decision_status(&record.status, &fields) {
        "accepted" => Some("An accepted decision is never edited in place."),
        "superseded" => Some("A superseded decision stays readable and is not edited."),
        _ => None,
    }
}

/// Document status. Superseded wins, then drift, then a missing approval or a
/// live run, then current.
#[must_use]
pub fn document_status(
    kind: &str,
    record_status: &str,
    fields: &Value,
    has_revision: bool,
    published_digest: Option<&str>,
    revision_digest: Option<&str>,
    run_state: Option<&str>,
) -> &'static str {
    if kind == "decision" && mapped_decision_status(record_status, fields) == "superseded" {
        return "superseded";
    }
    if has_revision && published_digest.is_some_and(|published| Some(published) != revision_digest)
    {
        return "drifted";
    }
    let live = matches!(run_state, Some("running" | "held"));
    if !has_revision || live {
        "pending"
    } else {
        "current"
    }
}

/// Body and fields a guard or an approval should read.
///
/// Evidence wins when it is a JSON object with `body` or `fields`. Otherwise
/// the record fields are the proposal. Planner evidence that is not that
/// object leaves the record fields in place.
#[must_use]
pub fn proposal_parts(record: &Record, evidence: Option<&str>) -> (String, Value) {
    if let Some(raw) = evidence.and_then(|text| serde_json::from_str::<Value>(text).ok()) {
        if raw.get("body").is_some() || raw.get("fields").is_some() {
            let body = raw
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let fields = raw.get("fields").cloned().unwrap_or_else(object);
            return (body, fields);
        }
    }
    let fields = serde_json::from_str(&record.fields_json).unwrap_or_else(|_| object());
    (String::new(), fields)
}

fn object() -> Value {
    Value::Object(Map::new())
}

fn fail_schema(rule: impl Into<String>) -> ProductError {
    ProductError::new(
        "schema_invalid",
        rule,
        "Fix the document fields and submit the draft again.",
    )
}

/// `schema_valid`. An empty context passes. A non-product record passes.
/// A decision that has none of the product keys passes so planner rows still load.
///
/// # Errors
///
/// Returns `schema_invalid` when a product document has a missing or mistyped field.
pub fn check_schema(record: Option<&Record>, evidence: Option<&str>) -> Result<(), ProductError> {
    let Some(record) = record else {
        return Ok(());
    };
    if !is_product_kind(&record.kind) {
        return Ok(());
    }
    let (_body, fields) = proposal_parts(record, evidence);
    if record.kind == "decision" && legacy_decision(&fields) {
        return Ok(());
    }
    match record.kind.as_str() {
        "goal" | "memory" => {
            require_string(&fields, "title")?;
        }
        "vision" => {
            require_string(&fields, "statement")?;
            require_strings(&fields, "principles")?;
            require_strings(&fields, "non_goals")?;
        }
        "persona" => {
            require_string(&fields, "name")?;
            require_strings(&fields, "goals")?;
            require_strings(&fields, "frustrations")?;
            require_string(&fields, "context")?;
            require_priority(&fields)?;
        }
        "decision" => {
            require_string(&fields, "context")?;
            require_string(&fields, "decision")?;
            require_consequences(&fields)?;
            if let Some(status) = fields.get("status") {
                let ok = matches!(
                    status.as_str(),
                    Some("proposed" | "accepted" | "superseded")
                );
                if !ok {
                    return Err(fail_schema(
                        "decision status must be proposed, accepted, or superseded.",
                    ));
                }
            }
        }
        "design" => {
            if !fields.get("tokens").is_some_and(Value::is_object) {
                return Err(fail_schema("design.tokens must be an object."));
            }
            require_strings(&fields, "principles")?;
            require_strings(&fields, "components_notes")?;
        }
        "experience" => {
            require_string(&fields, "journey")?;
            require_strings(&fields, "steps")?;
            require_states(&fields)?;
            require_strings(&fields, "copy_rules")?;
        }
        _ => {}
    }
    check_optional_refs(&fields)?;
    Ok(())
}

fn legacy_decision(fields: &Value) -> bool {
    let Some(map) = fields.as_object() else {
        return true;
    };
    [
        "context",
        "decision",
        "consequences",
        "status",
        "supersedes",
    ]
    .iter()
    .all(|key| !map.contains_key(*key))
}

fn require_string(fields: &Value, key: &str) -> Result<(), ProductError> {
    if fields.get(key).and_then(Value::as_str).is_some() {
        Ok(())
    } else {
        Err(fail_schema(format!("{key} must be a string.")))
    }
}

fn require_strings(fields: &Value, key: &str) -> Result<(), ProductError> {
    let Some(items) = fields.get(key).and_then(Value::as_array) else {
        return Err(fail_schema(format!("{key} must be an array of strings.")));
    };
    if items.iter().all(|item| item.as_str().is_some()) {
        Ok(())
    } else {
        Err(fail_schema(format!("{key} must be an array of strings.")))
    }
}

fn require_priority(fields: &Value) -> Result<(), ProductError> {
    match fields.get("priority") {
        Some(value) if value.as_str().is_some() || value.as_number().is_some() => Ok(()),
        Some(_) | None => Err(fail_schema(
            "priority must be a string or a number.".to_string(),
        )),
    }
}

fn require_consequences(fields: &Value) -> Result<(), ProductError> {
    match fields.get("consequences") {
        Some(Value::String(_)) => Ok(()),
        Some(Value::Array(items)) if items.iter().all(|item| item.as_str().is_some()) => Ok(()),
        Some(_) | None => Err(fail_schema(
            "consequences must be a string or an array of strings.".to_string(),
        )),
    }
}

fn require_states(fields: &Value) -> Result<(), ProductError> {
    let Some(states) = fields.get("states").and_then(Value::as_object) else {
        return Err(fail_schema(
            "states must be an object with empty, error, and loading strings.".to_string(),
        ));
    };
    for key in ["empty", "error", "loading"] {
        if states.get(key).and_then(Value::as_str).is_none() {
            return Err(fail_schema(format!("states.{key} must be a string.")));
        }
    }
    Ok(())
}

fn check_optional_refs(fields: &Value) -> Result<(), ProductError> {
    if let Some(value) = fields.get("supersedes") {
        if value.as_str().is_none() {
            return Err(fail_schema("supersedes must be a decision id."));
        }
    }
    if fields.get("cites").is_some() {
        require_strings(fields, "cites")?;
    }
    if fields.get("personas").is_some() {
        require_strings(fields, "personas")?;
    }
    Ok(())
}

/// `references_resolve`. Missing citations pass. An unknown id does not.
///
/// # Errors
///
/// Returns `reference_missing` when a cited id is absent or has the wrong kind.
/// Returns a store error when the lookup itself fails.
pub fn check_references(
    record: Option<&Record>,
    evidence: Option<&str>,
    store: &dyn Store,
) -> Result<(), ProductError> {
    let Some(record) = record else {
        return Ok(());
    };
    if !is_product_kind(&record.kind) {
        return Ok(());
    }
    let (_body, fields) = proposal_parts(record, evidence);
    if let Some(id) = fields.get("supersedes").and_then(Value::as_str) {
        expect_kind(store, id, &["decision", "epic"], "supersedes")?;
    }
    if let Some(ids) = fields.get("cites").and_then(Value::as_array) {
        for id in ids.iter().filter_map(Value::as_str) {
            expect_kind(store, id, &["decision", "epic"], "cites")?;
        }
    }
    if let Some(ids) = fields.get("personas").and_then(Value::as_array) {
        for id in ids.iter().filter_map(Value::as_str) {
            expect_kind(store, id, &["persona"], "personas")?;
        }
    }
    Ok(())
}

fn expect_kind(
    store: &dyn Store,
    id: &str,
    kinds: &[&str],
    field: &str,
) -> Result<(), ProductError> {
    match store.get_record(id) {
        Ok(row) if kinds.contains(&row.kind.as_str()) => Ok(()),
        Ok(row) => Err(ProductError::new(
            "reference_missing",
            format!("{field} '{id}' is a {}, not a product reference.", row.kind),
            "Cite an existing decision, epic, or persona.",
        )),
        Err(StoreError::NotFound(_)) => Err(ProductError::new(
            "reference_missing",
            format!("{field} '{id}' does not name an existing record."),
            "Cite an existing decision, epic, or persona.",
        )),
        Err(error) => Err(ProductError::new(
            "store",
            error.to_string(),
            "Check the daemon logs.",
        )),
    }
}

/// `tokens_valid`. Non-design records pass. A design document must carry
/// matching light and dark color roles and numeric scales.
///
/// # Errors
///
/// Returns `tokens_invalid` when a token is missing, mistyped, or unpaired.
pub fn check_tokens(record: Option<&Record>, evidence: Option<&str>) -> Result<(), ProductError> {
    let Some(tokens) = design_tokens(record, evidence) else {
        return Ok(());
    };
    validate_tokens(&tokens)
}

/// `contrast_ok`. Declared pairs are checked on both color sets.
///
/// # Errors
///
/// Returns `contrast_failed` when a pair is under its ratio or names a missing role.
pub fn check_contrast(record: Option<&Record>, evidence: Option<&str>) -> Result<(), ProductError> {
    let Some(tokens) = design_tokens(record, evidence) else {
        return Ok(());
    };
    let pairs = tokens
        .get("contrast")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for pair in &pairs {
        check_pair(&tokens, pair)?;
    }
    Ok(())
}

/// `no_orphan_tokens`. A `{token:path}` citation must exist in `tokens`.
///
/// # Errors
///
/// Returns `orphan_token` when a component note cites a missing path.
pub fn check_orphans(record: Option<&Record>, evidence: Option<&str>) -> Result<(), ProductError> {
    let Some(record) = record else {
        return Ok(());
    };
    if record.kind != "design" {
        return Ok(());
    }
    let (_body, fields) = proposal_parts(record, evidence);
    let Some(tokens) = fields.get("tokens") else {
        return Ok(());
    };
    let notes = fields
        .get("components_notes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for note in notes.iter().filter_map(Value::as_str) {
        for path in token_citations(note) {
            if lookup_path(tokens, &path).is_none() {
                return Err(ProductError::new(
                    "orphan_token",
                    format!("Component note cites missing token '{path}'."),
                    "Add the token or remove the citation.",
                ));
            }
        }
    }
    Ok(())
}

fn design_tokens(record: Option<&Record>, evidence: Option<&str>) -> Option<Value> {
    let record = record?;
    if record.kind != "design" {
        return None;
    }
    let (_body, fields) = proposal_parts(record, evidence);
    Some(fields.get("tokens").cloned().unwrap_or_else(object))
}

fn fail_tokens(rule: impl Into<String>) -> ProductError {
    ProductError::new(
        "tokens_invalid",
        rule,
        "Fix the design tokens and submit the draft again.",
    )
}

fn validate_tokens(tokens: &Value) -> Result<(), ProductError> {
    let color = tokens
        .get("color")
        .and_then(Value::as_object)
        .ok_or_else(|| fail_tokens("tokens.color must be an object."))?;
    let light = color
        .get("light")
        .and_then(Value::as_object)
        .ok_or_else(|| fail_tokens("tokens.color.light must be an object."))?;
    let dark = color
        .get("dark")
        .and_then(Value::as_object)
        .ok_or_else(|| fail_tokens("tokens.color.dark must be an object."))?;
    if light.len() != dark.len() || light.keys().any(|key| !dark.contains_key(key)) {
        let missing = light
            .keys()
            .find(|key| !dark.contains_key(*key))
            .map_or_else(|| "light".to_string(), ToString::to_string);
        return Err(fail_tokens(format!(
            "color.dark is missing role '{missing}' that color.light has."
        )));
    }
    for role in COLOR_ROLES {
        if !light.contains_key(*role) {
            return Err(fail_tokens(format!(
                "color.light is missing role '{role}'."
            )));
        }
    }
    for (name, value) in light {
        parse_hex(value.as_str().unwrap_or(""), name)?;
        let dark_value = dark.get(name).and_then(Value::as_str).unwrap_or("");
        parse_hex(dark_value, name)?;
    }
    require_scale(tokens, &["type", "scale"])?;
    require_scale(tokens, &["space"])?;
    require_scale(tokens, &["radius"])?;
    require_scale(tokens, &["elevation"])?;
    require_scale(tokens, &["motion"])?;
    if let Some(family) = tokens.get("type").and_then(|t| t.get("family")) {
        if family.as_str().is_none() {
            return Err(fail_tokens("tokens.type.family must be a string."));
        }
    }
    if let Some(pairs) = tokens.get("contrast") {
        if !pairs.is_array() {
            return Err(fail_tokens("tokens.contrast must be an array."));
        }
    }
    Ok(())
}

fn require_scale(tokens: &Value, path: &[&str]) -> Result<(), ProductError> {
    let mut cursor = tokens;
    for key in path {
        cursor = cursor.get(*key).ok_or_else(|| {
            fail_tokens(format!(
                "tokens.{} must be an object of numbers.",
                path.join(".")
            ))
        })?;
    }
    let map = cursor.as_object().ok_or_else(|| {
        fail_tokens(format!(
            "tokens.{} must be an object of numbers.",
            path.join(".")
        ))
    })?;
    for (name, value) in map {
        let number = value.as_f64().ok_or_else(|| {
            fail_tokens(format!(
                "tokens.{}.{name} must be a number.",
                path.join(".")
            ))
        })?;
        if !number.is_finite() || number < 0.0 {
            return Err(fail_tokens(format!(
                "tokens.{}.{name} must be a non-negative finite number.",
                path.join(".")
            )));
        }
    }
    Ok(())
}

fn parse_hex(text: &str, role: &str) -> Result<(u8, u8, u8), ProductError> {
    let bytes = text.as_bytes();
    if bytes.len() != 7 || bytes.first() != Some(&b'#') {
        return Err(fail_tokens(format!("color role '{role}' must be #RRGGBB.")));
    }
    let channel = |start: usize| -> Result<u8, ProductError> {
        let slice = bytes
            .get(start..start + 2)
            .ok_or_else(|| fail_tokens(format!("color role '{role}' must be #RRGGBB.")))?;
        let text = std::str::from_utf8(slice)
            .map_err(|_error| fail_tokens(format!("color role '{role}' must be #RRGGBB.")))?;
        u8::from_str_radix(text, 16)
            .map_err(|_error| fail_tokens(format!("color role '{role}' must be #RRGGBB.")))
    };
    Ok((channel(1)?, channel(3)?, channel(5)?))
}

fn check_pair(tokens: &Value, pair: &Value) -> Result<(), ProductError> {
    let foreground = pair
        .get("foreground")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ProductError::new(
                "contrast_failed",
                "A contrast pair needs a foreground role.",
                "Name a color role that exists in both sets.",
            )
        })?;
    let background = pair
        .get("background")
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ProductError::new(
                "contrast_failed",
                "A contrast pair needs a background role.",
                "Name a color role that exists in both sets.",
            )
        })?;
    let minimum = pair_minimum(pair);
    for set in ["light", "dark"] {
        let fg = color_of(tokens, set, foreground)?;
        let bg = color_of(tokens, set, background)?;
        let ratio = contrast_ratio_rgb(fg, bg);
        if ratio < minimum {
            return Err(ProductError::new(
                "contrast_failed",
                format!(
                    "{set} {foreground} on {background} has contrast {ratio:.4}, below {minimum}."
                ),
                "Raise the contrast or lower the declared minimum.",
            ));
        }
    }
    Ok(())
}

fn pair_minimum(pair: &Value) -> f64 {
    if let Some(value) = pair.get("minimum").and_then(Value::as_f64) {
        return value;
    }
    let large = pair.get("large").and_then(Value::as_bool).unwrap_or(false);
    let ui = pair.get("ui").and_then(Value::as_bool).unwrap_or(false);
    if large || ui {
        3.0
    } else {
        4.5
    }
}

fn color_of(tokens: &Value, set: &str, role: &str) -> Result<(u8, u8, u8), ProductError> {
    let text = tokens
        .get("color")
        .and_then(|c| c.get(set))
        .and_then(|s| s.get(role))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            ProductError::new(
                "contrast_failed",
                format!("Contrast pair names role '{role}', which is not in the {set} set."),
                "Declare the role in both color sets or remove the pair.",
            )
        })?;
    parse_hex(text, role).map_err(|_error| {
        ProductError::new(
            "contrast_failed",
            format!("Role '{role}' in the {set} set is not #RRGGBB."),
            "Use a six-digit sRGB color.",
        )
    })
}

fn token_citations(note: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = note;
    while let Some(start) = rest.find("{token:") {
        let after = rest.get(start + 7..).unwrap_or("");
        if let Some(end) = after.find('}') {
            let path = after.get(..end).unwrap_or("").trim();
            if !path.is_empty() {
                found.push(path.to_string());
            }
            rest = after.get(end + 1..).unwrap_or("");
        } else {
            break;
        }
    }
    found
}

fn lookup_path<'a>(tokens: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cursor = tokens;
    for key in path.split('.') {
        cursor = cursor.get(key)?;
    }
    Some(cursor)
}

/// WCAG relative-luminance contrast ratio of two `#RRGGBB` colors.
///
/// # Errors
///
/// Returns `contrast_failed` when either color is not `#RRGGBB`.
pub fn contrast_ratio(foreground: &str, background: &str) -> Result<f64, ProductError> {
    let fg = parse_hex(foreground, "foreground").map_err(|_error| {
        ProductError::new(
            "contrast_failed",
            "Foreground must be #RRGGBB.",
            "Use a six-digit sRGB color.",
        )
    })?;
    let bg = parse_hex(background, "background").map_err(|_error| {
        ProductError::new(
            "contrast_failed",
            "Background must be #RRGGBB.",
            "Use a six-digit sRGB color.",
        )
    })?;
    Ok(contrast_ratio_rgb(fg, bg))
}

fn contrast_ratio_rgb(fg: (u8, u8, u8), bg: (u8, u8, u8)) -> f64 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    (hi + 0.05) / (lo + 0.05)
}

fn relative_luminance((red, green, blue): (u8, u8, u8)) -> f64 {
    0.2126 * linearize(red) + 0.7152 * linearize(green) + 0.0722 * linearize(blue)
}

fn linearize(channel: u8) -> f64 {
    let s = f64::from(channel) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// Line diff. Equal texts produce an empty string. The first revision of a
/// document stores an empty diff without calling this.
#[must_use]
pub fn line_diff(before: &str, after: &str) -> String {
    if before == after {
        return String::new();
    }
    let left: Vec<&str> = before.split('\n').collect();
    let right: Vec<&str> = after.split('\n').collect();
    let rows = left.len().saturating_add(1);
    let cols = right.len().saturating_add(1);
    let mut table = vec![0_usize; rows.saturating_mul(cols)];
    let cell = |table: &[usize], row: usize, col: usize| -> usize {
        table
            .get(row.saturating_mul(cols).saturating_add(col))
            .copied()
            .unwrap_or(0)
    };
    for i in 0..left.len() {
        for j in 0..right.len() {
            let value = if left.get(i) == right.get(j) {
                cell(&table, i, j).saturating_add(1)
            } else {
                cell(&table, i, j.saturating_add(1)).max(cell(&table, i.saturating_add(1), j))
            };
            if let Some(slot) = table.get_mut(
                i.saturating_add(1)
                    .saturating_mul(cols)
                    .saturating_add(j.saturating_add(1)),
            ) {
                *slot = value;
            }
        }
    }
    let mut ops = Vec::new();
    let mut i = left.len();
    let mut j = right.len();
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && left.get(i - 1) == right.get(j - 1) {
            if let Some(line) = left.get(i - 1) {
                ops.push((" ", *line));
            }
            i -= 1;
            j -= 1;
        } else if j > 0 && (i == 0 || cell(&table, i, j - 1) >= cell(&table, i - 1, j)) {
            if let Some(line) = right.get(j - 1) {
                ops.push(("+", *line));
            }
            j -= 1;
        } else if let Some(line) = left.get(i.saturating_sub(1)) {
            ops.push(("-", *line));
            i = i.saturating_sub(1);
        } else {
            break;
        }
    }
    ops.reverse();
    let mut out = String::from("--- a\n+++ b\n");
    for (tag, line) in ops {
        out.push_str(tag);
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Export `tokens` as `json`, `css`, or `dtcg`.
///
/// JSON is `HBoard`'s own object, with sorted keys and a trailing newline.
/// CSS writes light roles on `:root` and dark color roles twice: inside
/// `@media (prefers-color-scheme: dark)` and on `[data-theme="dark"]`.
/// `dtcg` follows Design Tokens Format Module 2025.10.
///
/// # Errors
///
/// Returns `tokens_invalid` when the object is not a design token set, and
/// `bad_format` for an unknown format.
pub fn export_tokens(tokens: &Value, format: &str) -> Result<String, ProductError> {
    validate_tokens(tokens)?;
    match format {
        "json" => {
            let canonical = canonicalize_numbers(tokens)?;
            let text = serde_json::to_string(&canonical)
                .map_err(|_error| fail_tokens("tokens could not be encoded as JSON."))?;
            Ok(format!("{text}\n"))
        }
        "css" => Ok(export_css(tokens)?),
        "dtcg" => Ok(export_dtcg(tokens)?),
        _ => Err(ProductError::new(
            "bad_format",
            format!("Unknown token format '{format}'."),
            "Use json, css, or dtcg.",
        )),
    }
}

fn export_css(tokens: &Value) -> Result<String, ProductError> {
    let mut out = String::from(":root {\n");
    push_colors(&mut out, tokens, "light", "  ")?;
    push_shared(&mut out, tokens, "  ")?;
    out.push_str("}\n@media (prefers-color-scheme: dark) {\n  :root {\n");
    push_colors(&mut out, tokens, "dark", "    ")?;
    out.push_str("  }\n}\n[data-theme=\"dark\"] {\n");
    push_colors(&mut out, tokens, "dark", "  ")?;
    out.push_str("}\n");
    Ok(out)
}

fn push_colors(
    out: &mut String,
    tokens: &Value,
    set: &str,
    indent: &str,
) -> Result<(), ProductError> {
    let map = tokens
        .get("color")
        .and_then(|c| c.get(set))
        .and_then(Value::as_object)
        .ok_or_else(|| fail_tokens("color set is missing."))?;
    let mut names: Vec<&String> = map.keys().collect();
    names.sort();
    for name in names {
        let value = map.get(name).and_then(Value::as_str).unwrap_or("");
        out.push_str(indent);
        out.push_str("--color-");
        out.push_str(name);
        out.push_str(": ");
        out.push_str(value);
        out.push_str(";\n");
    }
    Ok(())
}

fn push_shared(out: &mut String, tokens: &Value, indent: &str) -> Result<(), ProductError> {
    push_dimension_group(out, tokens, &["type", "scale"], "--type-", "px", indent)?;
    if let Some(family) = tokens
        .get("type")
        .and_then(|t| t.get("family"))
        .and_then(Value::as_str)
    {
        out.push_str(indent);
        out.push_str("--font-family: ");
        out.push_str(&css_string(family));
        out.push_str(";\n");
    }
    push_dimension_group(out, tokens, &["space"], "--space-", "px", indent)?;
    push_dimension_group(out, tokens, &["radius"], "--radius-", "px", indent)?;
    push_dimension_group(out, tokens, &["elevation"], "--elevation-", "", indent)?;
    push_dimension_group(out, tokens, &["motion"], "--motion-", "ms", indent)?;
    Ok(())
}

fn push_dimension_group(
    out: &mut String,
    tokens: &Value,
    path: &[&str],
    prefix: &str,
    unit: &str,
    indent: &str,
) -> Result<(), ProductError> {
    let mut cursor = tokens;
    for key in path {
        cursor = cursor
            .get(*key)
            .ok_or_else(|| fail_tokens(format!("missing {}", path.join("."))))?;
    }
    let map = cursor
        .as_object()
        .ok_or_else(|| fail_tokens(format!("{} must be an object.", path.join("."))))?;
    let mut names: Vec<&String> = map.keys().collect();
    names.sort();
    for name in names {
        let number = map
            .get(name)
            .and_then(Value::as_f64)
            .ok_or_else(|| fail_tokens(format!("{}.{} must be a number.", path.join("."), name)))?;
        out.push_str(indent);
        out.push_str(prefix);
        out.push_str(name);
        out.push_str(": ");
        out.push_str(&css_number(number)?);
        out.push_str(unit);
        out.push_str(";\n");
    }
    Ok(())
}

fn css_number(number: f64) -> Result<String, ProductError> {
    let rendered = Number::from_f64(number)
        .ok_or_else(|| fail_tokens("a token number is not finite."))?
        .to_string();
    Ok(rendered.strip_suffix(".0").unwrap_or(&rendered).to_string())
}

fn css_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn export_dtcg(tokens: &Value) -> Result<String, ProductError> {
    let mut root = Map::new();
    root.insert("color".to_string(), dtcg_colors(tokens)?);
    root.insert("type".to_string(), dtcg_type(tokens)?);
    root.insert("space".to_string(), dtcg_dimension(tokens, "space")?);
    root.insert("radius".to_string(), dtcg_dimension(tokens, "radius")?);
    root.insert(
        "elevation".to_string(),
        dtcg_number_group(tokens, "elevation")?,
    );
    root.insert("motion".to_string(), dtcg_duration(tokens)?);
    let text = serde_json::to_string(&Value::Object(root))
        .map_err(|_error| fail_tokens("tokens could not be encoded as DTCG JSON."))?;
    Ok(format!("{text}\n"))
}

fn dtcg_colors(tokens: &Value) -> Result<Value, ProductError> {
    let mut color = Map::new();
    for set in ["light", "dark"] {
        let map = tokens
            .get("color")
            .and_then(|c| c.get(set))
            .and_then(Value::as_object)
            .ok_or_else(|| fail_tokens("color set is missing."))?;
        let mut group = Map::new();
        for (name, value) in map {
            let hex = value.as_str().unwrap_or("");
            let (red, green, blue) = parse_hex(hex, name)?;
            group.insert(
                name.clone(),
                serde_json::json!({
                    "$type": "color",
                    "$value": {
                        "colorSpace": "srgb",
                        "components": [
                            component(red)?,
                            component(green)?,
                            component(blue)?
                        ],
                        "hex": hex.to_ascii_lowercase()
                    }
                }),
            );
        }
        color.insert(set.to_string(), Value::Object(group));
    }
    Ok(Value::Object(color))
}

fn component(channel: u8) -> Result<Value, ProductError> {
    json_number(f64::from(channel) / 255.0)
}

fn dtcg_type(tokens: &Value) -> Result<Value, ProductError> {
    let mut group = Map::new();
    group.insert(
        "scale".to_string(),
        dtcg_dimension_at(tokens, &["type", "scale"])?,
    );
    if let Some(family) = tokens
        .get("type")
        .and_then(|t| t.get("family"))
        .and_then(Value::as_str)
    {
        group.insert(
            "family".to_string(),
            serde_json::json!({ "$type": "fontFamily", "$value": family }),
        );
    }
    Ok(Value::Object(group))
}

fn dtcg_dimension(tokens: &Value, key: &str) -> Result<Value, ProductError> {
    dtcg_dimension_at(tokens, &[key])
}

fn dtcg_dimension_at(tokens: &Value, path: &[&str]) -> Result<Value, ProductError> {
    let map = group_at(tokens, path)?;
    let mut group = Map::new();
    group.insert("$type".to_string(), Value::String("dimension".into()));
    for (name, value) in map {
        let number = value
            .as_f64()
            .ok_or_else(|| fail_tokens(format!("{name} must be a number.")))?;
        group.insert(
            name.clone(),
            serde_json::json!({
                "$value": { "value": json_number(number)?, "unit": "px" }
            }),
        );
    }
    Ok(Value::Object(group))
}

fn dtcg_number_group(tokens: &Value, key: &str) -> Result<Value, ProductError> {
    let map = group_at(tokens, &[key])?;
    let mut group = Map::new();
    group.insert("$type".to_string(), Value::String("number".into()));
    for (name, value) in map {
        let number = value
            .as_f64()
            .ok_or_else(|| fail_tokens(format!("{name} must be a number.")))?;
        group.insert(
            name.clone(),
            serde_json::json!({ "$value": json_number(number)? }),
        );
    }
    Ok(Value::Object(group))
}

fn dtcg_duration(tokens: &Value) -> Result<Value, ProductError> {
    let map = group_at(tokens, &["motion"])?;
    let mut group = Map::new();
    group.insert("$type".to_string(), Value::String("duration".into()));
    for (name, value) in map {
        let number = value
            .as_f64()
            .ok_or_else(|| fail_tokens(format!("{name} must be a number.")))?;
        group.insert(
            name.clone(),
            serde_json::json!({
                "$value": { "value": json_number(number)?, "unit": "ms" }
            }),
        );
    }
    Ok(Value::Object(group))
}

fn group_at<'a>(tokens: &'a Value, path: &[&str]) -> Result<&'a Map<String, Value>, ProductError> {
    let mut cursor = tokens;
    for key in path {
        cursor = cursor
            .get(*key)
            .ok_or_else(|| fail_tokens(format!("missing {}", path.join("."))))?;
    }
    cursor
        .as_object()
        .ok_or_else(|| fail_tokens(format!("{} must be an object.", path.join("."))))
}

fn json_number(number: f64) -> Result<Value, ProductError> {
    let rendered = Number::from_f64(number)
        .ok_or_else(|| fail_tokens("a token number is not finite."))?
        .to_string();
    let rendered = rendered.strip_suffix(".0").unwrap_or(&rendered);
    serde_json::from_str(rendered).map_err(|_error| fail_tokens("a token number is not finite."))
}

fn canonicalize_numbers(value: &Value) -> Result<Value, ProductError> {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (key, child) in map {
                out.insert(key.clone(), canonicalize_numbers(child)?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::new();
            for item in items {
                out.push(canonicalize_numbers(item)?);
            }
            Ok(Value::Array(out))
        }
        Value::Number(number) => {
            let parsed = number
                .as_f64()
                .ok_or_else(|| fail_tokens("a token number is not finite."))?;
            json_number(parsed)
        }
        Value::Null | Value::Bool(_) | Value::String(_) => Ok(value.clone()),
    }
}

/// Tokens from one approved design revision.
///
/// `revision_id` none uses the only approved design in the project. A pending
/// revision is never selected: only the approved mirror is read.
///
/// # Errors
///
/// Returns `no_approved_design` when nothing is approved, `ambiguous_design`
/// when several are and no revision was named, `revision_not_approved` when
/// the id is not in the approved mirror, and `tokens_invalid` when that
/// revision has no token object.
pub fn export_approved_tokens(
    store: &dyn Store,
    project: &str,
    revision_id: Option<&str>,
    format: &str,
) -> Result<String, ProductError> {
    let tokens = approved_token_object(store, project, revision_id)?;
    export_tokens(&tokens, format)
}

fn approved_token_object(
    store: &dyn Store,
    project: &str,
    revision_id: Option<&str>,
) -> Result<Value, ProductError> {
    let records = store
        .list_records_page(project, None, None)
        .map_err(|error| store_product(&error))?;
    let designs: Vec<Record> = records
        .into_iter()
        .filter(|record| record.kind == "design")
        .collect();
    let revision = if let Some(wanted) = revision_id {
        find_mirrored(&designs, store, wanted)?.ok_or_else(|| {
            ProductError::new(
                "revision_not_approved",
                format!("Revision '{wanted}' is not an approved design revision."),
                "Export an approved revision id, or omit it when only one design is approved.",
            )
        })?
    } else {
        let mut approved = Vec::new();
        for record in &designs {
            if let Some(pointer) = store
                .document_pointer(&record.id)
                .map_err(|error| store_product(&error))?
            {
                approved.push((record.id.clone(), pointer.revision_id));
            }
        }
        let (doc_id, revision) = match approved.len() {
            0 => {
                return Err(ProductError::new(
                    "no_approved_design",
                    "This project has no approved design document.",
                    "Approve a design document before exporting tokens.",
                ));
            }
            1 => approved.into_iter().next().ok_or_else(|| {
                ProductError::new(
                    "no_approved_design",
                    "This project has no approved design document.",
                    "Approve a design document before exporting tokens.",
                )
            })?,
            _ => {
                return Err(ProductError::new(
                    "ambiguous_design",
                    "Several approved design documents exist.",
                    "Pass the approved revision id.",
                ));
            }
        };
        find_mirrored_one(store, &doc_id, &revision)?.ok_or_else(|| {
            ProductError::new(
                "revision_not_approved",
                format!("Revision '{revision}' is not in the approved mirror."),
                "Export an approved revision id.",
            )
        })?
    };
    revision
        .fields
        .get("tokens")
        .cloned()
        .filter(Value::is_object)
        .ok_or_else(|| fail_tokens("The approved revision has no tokens object."))
}

fn find_mirrored(
    designs: &[Record],
    store: &dyn Store,
    revision_id: &str,
) -> Result<Option<crate::store::content::Revision>, ProductError> {
    for record in designs {
        if let Some(found) = find_mirrored_one(store, &record.id, revision_id)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn find_mirrored_one(
    store: &dyn Store,
    doc_id: &str,
    revision_id: &str,
) -> Result<Option<crate::store::content::Revision>, ProductError> {
    let revisions = store
        .list_mirrored_revisions(doc_id)
        .map_err(|error| store_product(&error))?;
    Ok(revisions
        .into_iter()
        .find(|revision| revision.revision_id == revision_id))
}

fn store_product(error: &StoreError) -> ProductError {
    ProductError::new("store", error.to_string(), "Check the daemon logs.")
}

/// A small valid token set used by tests and the export examples.
#[must_use]
pub fn sample_tokens() -> Value {
    serde_json::json!({
        "color": {
            "light": {
                "background": "#ffffff",
                "surface": "#f4f4f5",
                "text": "#111111",
                "accent": "#1d4ed8",
                "danger": "#b91c1c"
            },
            "dark": {
                "background": "#111111",
                "surface": "#1c1c1f",
                "text": "#f5f5f5",
                "accent": "#93c5fd",
                "danger": "#fca5a5"
            }
        },
        "type": { "scale": { "body": 16, "title": 24 }, "family": "Source Sans 3" },
        "space": { "sm": 4, "md": 8 },
        "radius": { "sm": 4 },
        "elevation": { "flat": 0, "raised": 2 },
        "motion": { "fast": 120 },
        "contrast": [
            { "foreground": "text", "background": "background", "minimum": 4.5 },
            { "foreground": "accent", "background": "surface", "minimum": 3.0, "ui": true }
        ]
    })
}

#[cfg(test)]
mod tests {
    use super::{
        check_contrast, check_orphans, check_schema, check_tokens, contrast_ratio, export_tokens,
        line_diff, mapped_decision_status, sample_tokens,
    };
    use crate::store::Record;
    use serde_json::json;

    #[expect(
        clippy::needless_pass_by_value,
        reason = "callers hand over an owned JSON value"
    )]
    fn record(kind: &str, fields: serde_json::Value) -> Record {
        Record {
            id: "doc".into(),
            project: "default".into(),
            kind: kind.into(),
            status: "open".into(),
            fields_json: fields.to_string(),
            links_json: "[]".into(),
            team: None,
            workflow: None,
            run_id: None,
            frozen_digest: None,
            hold_json: None,
            version: 1,
            created_at: "t".into(),
            updated_at: "t".into(),
            domains: Vec::new(),
        }
    }

    #[test]
    fn wcag_vectors_and_boundary() {
        let black = contrast_ratio("#000000", "#ffffff").unwrap();
        let white = contrast_ratio("#ffffff", "#ffffff").unwrap();
        let pass = contrast_ratio("#767676", "#ffffff").unwrap();
        let fail = contrast_ratio("#777777", "#ffffff").unwrap();
        assert!((black - 21.0).abs() < 1e-9, "black on white is {black}");
        assert!((white - 1.0).abs() < 1e-9, "white on white is {white}");
        assert!(pass >= 4.5, "767676 on white is {pass}");
        assert!(fail < 4.5, "777777 on white is {fail}");
        assert!(fail > 4.4, "777777 on white is {fail}");
    }

    fn put(value: &mut serde_json::Value, key: &str, next: serde_json::Value) {
        if let Some(object) = value.as_object_mut() {
            object.insert(key.to_string(), next);
        }
    }

    fn paint(tokens: &mut serde_json::Value, set: &str, role: &str, hex: &str) {
        let Some(color) = tokens.get_mut("color") else {
            return;
        };
        let Some(set) = color.get_mut(set) else {
            return;
        };
        put(set, role, json!(hex));
    }

    #[test]
    fn contrast_pair_refuses_undefined_role_and_low_ratio() {
        let tokens = sample_tokens();
        let rec = record(
            "design",
            json!({"tokens": tokens, "principles": [], "components_notes": []}),
        );
        assert!(check_contrast(Some(&rec), None).is_ok(), "sample passes");
        let mut missing = sample_tokens();
        put(
            &mut missing,
            "contrast",
            json!([{ "foreground": "missing", "background": "background" }]),
        );
        let rec = record(
            "design",
            json!({"tokens": missing, "principles": [], "components_notes": []}),
        );
        let err = check_contrast(Some(&rec), None).unwrap_err();
        assert_eq!(err.code, "contrast_failed", "{}", err.rule);
        let mut low = sample_tokens();
        paint(&mut low, "light", "text", "#777777");
        paint(&mut low, "dark", "text", "#777777");
        paint(&mut low, "dark", "background", "#ffffff");
        put(
            &mut low,
            "contrast",
            json!([{ "foreground": "text", "background": "background", "minimum": 4.5 }]),
        );
        let rec = record(
            "design",
            json!({"tokens": low, "principles": [], "components_notes": []}),
        );
        assert_eq!(
            check_contrast(Some(&rec), None).unwrap_err().code,
            "contrast_failed"
        );
    }

    #[test]
    fn dark_set_must_match_light_roles() {
        let mut tokens = sample_tokens();
        if let Some(dark) = tokens
            .get_mut("color")
            .and_then(|color| color.get_mut("dark"))
            .and_then(|set| set.as_object_mut())
        {
            dark.remove("danger");
        }
        let rec = record(
            "design",
            json!({"tokens": tokens, "principles": [], "components_notes": []}),
        );
        let err = check_tokens(Some(&rec), None).unwrap_err();
        assert_eq!(err.code, "tokens_invalid", "{}", err.rule);
        assert!(err.rule.contains("danger"), "{}", err.rule);
    }

    #[test]
    fn each_kind_accepts_a_complete_revision_and_refuses_a_gap() {
        let cases = [
            (
                "vision",
                json!({"statement": "A board people trust.", "principles": ["plain"], "non_goals": ["canon"]}),
                "statement",
            ),
            (
                "persona",
                json!({"name": "Ada", "goals": ["ship"], "frustrations": ["drift"], "context": "owner", "priority": 1}),
                "name",
            ),
            (
                "decision",
                json!({"context": "now", "decision": "ship", "consequences": "later"}),
                "context",
            ),
            (
                "design",
                json!({"tokens": sample_tokens(), "principles": ["contrast"], "components_notes": []}),
                "tokens",
            ),
            (
                "experience",
                json!({"journey": "file", "steps": ["draft"], "states": {"empty": "none", "error": "fix", "loading": "wait"}, "copy_rules": ["short"]}),
                "journey",
            ),
        ];
        for (kind, fields, drop_key) in cases {
            let rec = record(kind, fields.clone());
            assert!(check_schema(Some(&rec), None).is_ok(), "{kind} valid");
            let mut broken = fields;
            if let Some(object) = broken.as_object_mut() {
                object.remove(drop_key);
            }
            let rec = record(kind, broken);
            assert_eq!(
                check_schema(Some(&rec), None).unwrap_err().code,
                "schema_invalid",
                "{kind} invalid"
            );
        }
    }

    #[test]
    fn legacy_decision_maps_and_loads() {
        let fields = json!({"title": "Ship it", "criterion": "done", "cited": []});
        assert_eq!(mapped_decision_status("open", &fields), "proposed");
        assert_eq!(mapped_decision_status("approved", &fields), "accepted");
        assert_eq!(
            mapped_decision_status("open", &json!({"status": "superseded"})),
            "superseded"
        );
        let rec = record("decision", fields);
        assert!(check_schema(Some(&rec), None).is_ok(), "planner row loads");
        let bad = record(
            "decision",
            json!({"context": "c", "decision": "d", "consequences": "k", "status": "open"}),
        );
        assert_eq!(
            check_schema(Some(&bad), None).unwrap_err().code,
            "schema_invalid"
        );
    }

    #[test]
    fn orphan_citation_fails_and_known_citation_passes() {
        let tokens = sample_tokens();
        let ok = record(
            "design",
            json!({"tokens": tokens, "principles": [], "components_notes": ["Uses {token:color.light.text}."]}),
        );
        assert!(check_orphans(Some(&ok), None).is_ok(), "known token");
        let bad = record(
            "design",
            json!({"tokens": tokens, "principles": [], "components_notes": ["Uses {token:color.light.missing}."]}),
        );
        assert_eq!(
            check_orphans(Some(&bad), None).unwrap_err().code,
            "orphan_token"
        );
    }

    #[test]
    fn exports_are_deterministic() {
        let tokens = sample_tokens();
        let json_a = export_tokens(&tokens, "json").unwrap();
        let json_b = export_tokens(&tokens, "json").unwrap();
        assert_eq!(json_a, json_b, "json bytes");
        assert!(json_a.ends_with('\n'), "trailing newline");
        let css_a = export_tokens(&tokens, "css").unwrap();
        let css_b = export_tokens(&tokens, "css").unwrap();
        assert_eq!(css_a, css_b, "css bytes");
        assert!(css_a.contains(":root {"), "{css_a}");
        assert!(
            css_a.contains("@media (prefers-color-scheme: dark)"),
            "{css_a}"
        );
        assert!(css_a.contains("[data-theme=\"dark\"]"), "{css_a}");
        let dtcg_a = export_tokens(&tokens, "dtcg").unwrap();
        let dtcg_b = export_tokens(&tokens, "dtcg").unwrap();
        assert_eq!(dtcg_a, dtcg_b, "dtcg bytes");
        assert!(dtcg_a.contains("\"$type\":\"color\""), "{dtcg_a}");
        assert!(dtcg_a.contains("\"colorSpace\":\"srgb\""), "{dtcg_a}");
        assert!(dtcg_a.contains("\"unit\":\"px\""), "{dtcg_a}");
        assert!(dtcg_a.contains("\"unit\":\"ms\""), "{dtcg_a}");
        assert!(
            line_diff("a\nb", "a\nc").contains("-b"),
            "diff marks the old line"
        );
        assert_eq!(line_diff("same", "same"), "");
    }
}
