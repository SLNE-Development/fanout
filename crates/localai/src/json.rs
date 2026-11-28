//! Robust extraction of JSON from LLM output (reasoning blocks, code fences, chatter, truncation).

/// Removes `<think>…</think>` reasoning blocks some models emit before the answer.
pub fn strip_reasoning(text: &str) -> &str {
    if let Some(pos) = text.rfind("</think>") {
        return &text[pos + "</think>".len()..];
    }
    // Unclosed block: the answer never came, or the tag is just a stray prefix.
    text.strip_prefix("<think>").unwrap_or(text)
}

/// Finds the first JSON object/array in `text` and repairs common defects:
/// surrounding prose or Markdown fences, trailing commas, Python literals (`True`/`False`/`None`) and
/// output truncated before the closing brackets. Returns `None` if there is no `{` or `[` at all.
pub fn extract_json(text: &str) -> Option<String> {
    let t = strip_reasoning(text);
    let start = t.find(['{', '['])?;
    let mut out = String::new();
    let mut stack: Vec<char> = Vec::new();
    let mut in_str = false;
    let mut esc = false;

    for c in t[start..].chars() {
        if in_str {
            match c {
                // Raw control characters inside strings are invalid JSON; models emit them anyway.
                '\n' => out.push_str("\\n"),
                '\r' => {}
                '\t' => out.push_str("\\t"),
                _ => out.push(c),
            }
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        match c {
            '"' => {
                in_str = true;
                out.push(c);
            }
            '{' => {
                stack.push('}');
                out.push(c);
            }
            '[' => {
                stack.push(']');
                out.push(c);
            }
            '}' | ']' => {
                trim_trailing_comma(&mut out);
                if stack.last() == Some(&c) {
                    stack.pop();
                }
                out.push(c);
                if stack.is_empty() {
                    return Some(fix_literals(&out));
                }
            }
            _ => out.push(c),
        }
    }

    // Truncated output: close what is open.
    if in_str {
        if esc {
            out.pop();
        }
        out.push('"');
    }
    let trimmed = out.trim_end();
    if trimmed.ends_with(':') {
        out.truncate(trimmed.len());
        out.push_str("null");
    }
    while let Some(close) = stack.pop() {
        trim_trailing_comma(&mut out);
        out.push(close);
    }
    Some(fix_literals(&out))
}

fn trim_trailing_comma(out: &mut String) {
    let len = out.trim_end().len();
    if out[..len].ends_with(',') {
        out.truncate(len - 1);
    } else {
        out.truncate(len);
    }
}

/// Replaces `True`/`False`/`None` outside of strings with JSON literals.
fn fix_literals(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_str = false;
    let mut esc = false;
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        out.push_str(match word.as_str() {
            "True" => "true",
            "False" => "false",
            "None" => "null",
            w => w,
        });
        word.clear();
    };
    for c in s.chars() {
        if in_str {
            out.push(c);
            if esc {
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '"' {
                in_str = false;
            }
            continue;
        }
        if c.is_ascii_alphabetic() {
            word.push(c);
            continue;
        }
        flush(&mut word, &mut out);
        if c == '"' {
            in_str = true;
        }
        out.push(c);
    }
    flush(&mut word, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn parse(s: &str) -> Value {
        serde_json::from_str(&extract_json(s).expect("json found")).expect("valid json")
    }

    #[test]
    fn plain_and_fenced() {
        assert_eq!(parse(r#"{"a":1}"#), json!({"a":1}));
        assert_eq!(
            parse("Klar! Hier ist das Ergebnis:\n```json\n{\"a\": [1, 2]}\n```\nViel Erfolg!"),
            json!({"a":[1,2]})
        );
    }

    #[test]
    fn strips_reasoning() {
        assert_eq!(
            parse("<think>Ich brauche {\"x\": 0}…</think>\n{\"ok\": true}"),
            json!({"ok":true})
        );
        assert_eq!(
            strip_reasoning("<think>noch nicht fertig"),
            "noch nicht fertig"
        );
    }

    #[test]
    fn repairs_trailing_commas_and_literals() {
        assert_eq!(
            parse(r#"{"a": [1, 2,], "b": True, "c": None, "d": "True,]",}"#),
            json!({"a":[1,2],"b":true,"c":null,"d":"True,]"})
        );
    }

    #[test]
    fn repairs_truncation() {
        assert_eq!(
            parse(r#"{"titles": ["Eins", "Zwei", "Dr"#),
            json!({"titles":["Eins","Zwei","Dr"]})
        );
        assert_eq!(parse(r#"{"a": {"b": 1,"#), json!({"a":{"b":1}}));
        assert_eq!(parse(r#"{"a":"#), json!({"a":null}));
    }

    #[test]
    fn escapes_raw_newlines_in_strings() {
        assert_eq!(
            parse("{\"text\": \"Zeile 1\nZeile 2\"}"),
            json!({"text":"Zeile 1\nZeile 2"})
        );
    }

    #[test]
    fn braces_inside_strings_do_not_confuse() {
        assert_eq!(
            parse(r#"{"t": "a } b { \" c"} danach {"x":1}"#),
            json!({"t":"a } b { \" c"})
        );
        assert!(extract_json("kein json hier").is_none());
    }
}
