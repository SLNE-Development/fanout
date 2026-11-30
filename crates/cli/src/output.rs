//! Human-readable output: tables for lists, key/value blocks for objects. `--json` prints raw JSON.

use serde_json::Value;

/// Columns shown first when present (in this order).
const PREFERRED: &[&str] = &[
    "id",
    "name",
    "title",
    "display_name",
    "platform",
    "status",
    "kind",
    "risk",
    "command",
    "summary",
    "scheduled_at",
    "campaign",
    "views",
    "count",
    "created_at",
    "expires_at",
];
const MAX_COLUMNS: usize = 7;
const MAX_CELL: usize = 48;

pub fn print_json(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
}

fn scalar(v: &Value) -> Option<String> {
    match v {
        Value::Null => Some("–".into()),
        Value::Bool(b) => Some(if *b { "ja" } else { "nein" }.into()),
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

/// A short text for any value (nested values: names/titles or a count).
pub fn cell(v: &Value) -> String {
    if let Some(s) = scalar(v) {
        return s;
    }
    match v {
        Value::Array(a) if a.is_empty() => "–".into(),
        Value::Array(a) => {
            let names: Vec<String> = a.iter().filter_map(label).collect();
            if names.len() == a.len() {
                names.join(", ")
            } else {
                format!("{} Einträge", a.len())
            }
        }
        Value::Object(_) => label(v).unwrap_or_else(|| "{…}".into()),
        _ => String::new(),
    }
}

/// `display_name`, `name`, `title`, `platform` or a scalar.
fn label(v: &Value) -> Option<String> {
    if let Some(s) = scalar(v) {
        return Some(s);
    }
    for k in ["display_name", "name", "title", "platform"] {
        if let Some(s) = v.get(k).and_then(Value::as_str) {
            return Some(s.to_owned());
        }
    }
    v.get("channel").and_then(label)
}

fn truncate(s: &str, max: usize) -> String {
    let one_line = s.replace(['\n', '\r'], " ");
    if one_line.chars().count() <= max {
        one_line
    } else {
        let mut t: String = one_line.chars().take(max - 1).collect();
        t.push('…');
        t
    }
}

/// Picks the columns of a table from the rows' keys.
pub fn columns(rows: &[Value]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for r in rows.iter().take(20) {
        if let Value::Object(m) = r {
            for k in m.keys() {
                if !keys.contains(k) {
                    keys.push(k.clone());
                }
            }
        }
    }
    let mut cols: Vec<String> = PREFERRED
        .iter()
        .filter(|p| keys.iter().any(|k| k == *p))
        .map(|s| s.to_string())
        .collect();
    for k in &keys {
        if cols.len() >= MAX_COLUMNS {
            break;
        }
        let simple = rows
            .iter()
            .all(|r| r.get(k).is_none_or(|v| scalar(v).is_some()));
        if !cols.contains(k) && simple && !k.ends_with("_schema") {
            cols.push(k.clone());
        }
    }
    cols.truncate(MAX_COLUMNS);
    cols
}

pub fn table(rows: &[Value], cols: &[String]) -> String {
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            cols.iter()
                .map(|c| truncate(&r.get(c).map(cell).unwrap_or_else(|| "–".into()), MAX_CELL))
                .collect()
        })
        .collect();
    let widths: Vec<usize> = cols
        .iter()
        .enumerate()
        .map(|(i, c)| {
            cells
                .iter()
                .map(|r| r[i].chars().count())
                .chain([c.chars().count()])
                .max()
                .unwrap_or(0)
        })
        .collect();
    let pad = |s: &str, w: usize| format!("{s}{}", " ".repeat(w.saturating_sub(s.chars().count())));
    let mut out = String::new();
    let head: Vec<String> = cols
        .iter()
        .enumerate()
        .map(|(i, c)| pad(&c.to_uppercase(), widths[i]))
        .collect();
    out.push_str(head.join("  ").trim_end());
    out.push('\n');
    for r in &cells {
        let line: Vec<String> = r
            .iter()
            .enumerate()
            .map(|(i, c)| pad(c, widths[i]))
            .collect();
        out.push_str(line.join("  ").trim_end());
        out.push('\n');
    }
    out
}

pub fn key_values(v: &Value) -> String {
    let Value::Object(m) = v else {
        return cell(v) + "\n";
    };
    let width = m.keys().map(|k| k.chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    for (k, val) in m {
        if k.ends_with("_schema") {
            continue;
        }
        out.push_str(&format!("{k:width$}  {}\n", truncate(&cell(val), 100)));
    }
    out
}

/// Prints `v` for humans: arrays as tables, objects as key/value lines.
pub fn render(v: &Value) -> String {
    match v {
        Value::Array(rows) if rows.is_empty() => "(keine Einträge)\n".into(),
        Value::Array(rows) if rows.iter().all(Value::is_object) => {
            let cols = columns(rows);
            table(rows, &cols)
        }
        Value::Array(rows) => rows.iter().map(|r| format!("{}\n", cell(r))).collect(),
        Value::Object(_) => key_values(v),
        Value::Null => String::new(),
        other => format!("{}\n", cell(other)),
    }
}

pub fn print(v: &Value, json: bool) {
    if json {
        print_json(v);
    } else {
        print!("{}", render(v));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tables_pick_preferred_columns() {
        let rows = vec![
            json!({"title": "Herbst", "id": "1", "status": "draft", "targets": [{"channel": {"display_name": "YT"}}], "description": "lang"}),
            json!({"title": "Winter", "id": "2", "status": "scheduled", "targets": [], "description": "x"}),
        ];
        let out = render(&json!(rows));
        let first = out.lines().next().unwrap();
        assert!(first.starts_with("ID"));
        assert!(first.contains("TITLE") && first.contains("STATUS"));
        assert!(out.contains("Winter"));
    }

    #[test]
    fn cells_summarise_nested_values() {
        assert_eq!(cell(&json!([{"display_name": "A"}, {"name": "B"}])), "A, B");
        assert_eq!(cell(&json!(null)), "–");
        assert_eq!(cell(&json!(true)), "ja");
        assert_eq!(truncate("a\nb", 10), "a b");
    }
}
