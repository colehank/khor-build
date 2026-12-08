//! Bounded labels for historical Codex `exec` envelopes. Read literal call
//! arguments only; never execute code or infer shell operations from words.
const MAX_CODE: usize = 64 * 1024;
fn space(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}
fn ident(bytes: &[u8], at: usize) -> usize {
    let mut end = at;
    while bytes
        .get(end)
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
    {
        end += 1;
    }
    end
}
fn quoted(code: &str, at: usize) -> Option<(usize, Option<String>)> {
    let bytes = code.as_bytes();
    let quote = *bytes.get(at)?;
    if !matches!(quote, b'\'' | b'"' | b'`') {
        return None;
    }
    let mut end = at + 1;
    while end < bytes.len() {
        if bytes[end] == b'\\' {
            end += 2;
            continue;
        }
        if bytes[end] == quote {
            let value = if quote == b'"' {
                serde_json::from_str(&code[at..=end]).ok()
            } else if quote == b'\'' {
                let mut json = String::from("\"");
                let mut chars = code[at + 1..end].chars();
                while let Some(ch) = chars.next() {
                    match ch {
                        '\\' => match chars.next() {
                            Some('\'') => json.push('\''),
                            Some(next) => {
                                json.push('\\');
                                json.push(next);
                            }
                            None => return None,
                        },
                        '"' => json.push_str("\\\""),
                        _ => json.push(ch),
                    }
                }
                json.push('"');
                serde_json::from_str(&json).ok()
            } else {
                None
            };
            return Some((end + 1, value));
        }
        end += 1;
    }
    None
}
fn first_argument(code: &str, at: usize) -> Option<String> {
    let bytes = code.as_bytes();
    let mut at = space(bytes, at);
    if bytes.get(at) != Some(&b'{') {
        return None;
    }
    at = space(bytes, at + 1);
    let (end, key) = if matches!(bytes.get(at), Some(b'\'' | b'"')) {
        let (end, value) = quoted(code, at)?;
        (end, value?)
    } else {
        let end = ident(bytes, at);
        (end, code.get(at..end)?.to_owned())
    };
    if !matches!(key.as_str(), "cmd" | "command" | "description" | "title") {
        return None;
    }
    at = space(bytes, end);
    if bytes.get(at) != Some(&b':') {
        return None;
    }
    quoted(code, space(bytes, at + 1))?.1
}
fn short(text: &str, limit: usize) -> String {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|ch| !ch.is_control())
        .take(limit)
        .collect()
}
pub(crate) fn summarize(code: &str) -> Option<String> {
    let mut end = code.len().min(MAX_CODE);
    while !code.is_char_boundary(end) {
        end -= 1;
    }
    let code = &code[..end];
    let bytes = code.as_bytes();
    let mut at = 0;
    let mut labels = Vec::new();
    let mut calls = 0;
    while at < bytes.len() && calls < 32 {
        if matches!(bytes[at], b'\'' | b'"' | b'`') {
            let Some((end, _)) = quoted(code, at) else {
                break;
            };
            at = end;
            continue;
        }
        if bytes[at..].starts_with(b"//") {
            at += bytes[at..]
                .iter()
                .position(|b| *b == b'\n')
                .unwrap_or(bytes.len() - at);
            continue;
        }
        if bytes[at..].starts_with(b"/*") {
            let Some(end) = bytes[at + 2..].windows(2).position(|pair| pair == b"*/") else {
                break;
            };
            at += end + 4;
            continue;
        }
        // Division and regex syntax are ambiguous without a complete JS AST.
        // Stop at that boundary rather than recognizing calls inside a regex.
        if bytes[at] == b'/' {
            break;
        }
        let boundary = at == 0
            || !(bytes[at - 1].is_ascii_alphanumeric()
                || matches!(bytes[at - 1], b'_' | b'$' | b'.'));
        if boundary && bytes[at..].starts_with(b"tools.") {
            let start = at + 6;
            let end = ident(bytes, start);
            let open = space(bytes, end);
            if end > start && bytes.get(open) == Some(&b'(') {
                let name = &code[start..end];
                let label = if name == "exec_command" {
                    first_argument(code, open + 1)
                        .map(|text| short(&text, 120))
                        .filter(|text| !text.is_empty())
                        .unwrap_or_else(|| name.into())
                } else {
                    name.into()
                };
                calls += 1;
                if labels.len() < 3 && !labels.contains(&label) {
                    labels.push(label);
                }
                at = open + 1;
                continue;
            }
        }
        at += 1;
    }
    if labels.is_empty() {
        return None;
    }
    Some(labels.join(" · ").chars().take(240).collect())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_commands_are_the_label_not_the_exec_envelope() {
        assert_eq!(summarize(r#"const r=await tools.exec_command({cmd:"git status --short",yield_time_ms:1000});"#).as_deref(),Some("git status --short"));
        assert_eq!(
            summarize("await tools.exec_command({'cmd':'rg --files src'});").as_deref(),
            Some("rg --files src")
        );
        assert_eq!(summarize(r#"await Promise.all([tools.exec_command({cmd:"git status"}),tools.exec_command({cmd:"git diff"})])"#).as_deref(),Some("git status · git diff"));
    }
    #[test]
    fn strings_comments_templates_and_dynamic_values_do_not_invent_operations() {
        assert!(summarize(r#"const text='tools.exec_command({cmd:"fake"})'; // tools.exec_command({cmd:"fake"})"#).is_none());
        assert!(
            summarize("/* tools.exec_command({cmd:'fake'}) */ `tools.exec_command({cmd:'fake'})`")
                .is_none()
        );
        assert_eq!(
            summarize("await tools.exec_command({cmd:dynamic});").as_deref(),
            Some("exec_command")
        );
        assert_eq!(
            summarize("await tools.write_stdin({session_id:123,chars:''});").as_deref(),
            Some("write_stdin")
        );
    }
    #[test]
    fn escaped_unicode_and_large_inputs_stay_bounded() {
        assert_eq!(
            summarize(r#"await tools.exec_command({cmd:'printf \'你好\''});"#).as_deref(),
            Some("printf '你好'")
        );
        assert!(
            summarize(&format!(
                "{}tools.exec_command({{cmd:\"late\"}})",
                " ".repeat(MAX_CODE + 10)
            ))
            .is_none()
        );
        assert!(
            summarize(&format!(
                "tools.exec_command({{cmd:{}}})",
                serde_json::to_string(&"x".repeat(1000)).unwrap()
            ))
            .unwrap()
            .chars()
            .count()
                <= 240
        );
    }
}
