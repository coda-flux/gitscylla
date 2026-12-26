//! Talks to the Antigravity CLI. It silently drops what is over 192,000 bytes in one message,
//! so a longer prompt is sent as several messages of one conversation.

use serde_json::{json, Value};

/// Below the limit of 192,000, because it counts some text of its own.
const MESSAGE: usize = 180_000;

pub fn parts(prompt: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = prompt;
    while rest.len() > MESSAGE {
        let end = rest.floor_char_boundary(MESSAGE);
        let end = rest[..end].rfind('\n').map(|line| line + 1).filter(|line| *line > end / 2).unwrap_or(end);
        let (part, after) = rest.split_at(end);
        parts.push(part);
        rest = after;
    }
    parts.push(rest);
    parts
}

/// The input for one conversation, with one message in each line.
pub fn messages(prompt: &str) -> String {
    let parts = parts(prompt);
    let all = parts.len();
    let mut input = String::new();
    for (index, part) in parts.iter().enumerate() {
        let text = match index + 1 {
            _ if all == 1 => (*part).to_owned(),
            last if last == all => format!("This is part {last} of {all}, the last one. Now carry out the whole request.\n\n{part}"),
            number => format!(
                "This request is too long for one message, so it comes in {all} parts that continue each other directly. This is part {number}. Reply with only OK, use no tools, and wait for the last part.\n\n{part}"
            ),
        };
        input.push_str(&json!({"event": "user", "message": {"content": text}}).to_string());
        input.push('\n');
    }
    input
}

/// What the model wrote, from one line of the output.
pub fn written_text(line: &[u8]) -> String {
    let event: Value = serde_json::from_slice(line).unwrap_or_default();
    let step = &event["step_update"];
    // The last update of a step repeats all of its text.
    if step["step_type"] != "agent_response" || step["state"] != "ACTIVE" {
        return String::new();
    }
    step["text_delta"].as_str().unwrap_or_default().to_owned()
}

/// The answer to the last of `count` messages.
pub fn answer(output: &str, count: usize) -> Result<String, String> {
    let results: Vec<Value> = output
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["event"] == "result")
        .map(|mut event| event["result"].take())
        .collect();
    if let Some(failed) = results.iter().find(|result| result["status"] != "SUCCESS") {
        let status = failed["status"].as_str().unwrap_or("no status");
        return Err(failed["error"].as_str().filter(|error| !error.is_empty()).map_or_else(|| format!("it ended with {status}"), str::to_owned));
    }
    if results.len() != count {
        return Err(format!("it answered {} of {count} messages", results.len()));
    }
    Ok(results.last().and_then(|result| result["response"].as_str()).unwrap_or_default().trim().to_owned())
}

fn own_settings() -> Value {
    let path = std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(".gemini/antigravity-cli/settings.json");
    std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()).unwrap_or_default()
}

/// The model it uses when none is chosen.
pub fn own_model() -> String {
    own_settings()["model"].as_str().unwrap_or_default().to_owned()
}

/// Settings that allow reading files but no changes, whatever mode the user has set.
pub fn read_only_settings() -> String {
    read_only(&own_settings())
}

fn read_only(own: &Value) -> String {
    // The user's own rules are repeated, in case these replace them.
    let rules = |kind: &str| own["permissions"][kind].as_array().cloned().unwrap_or_default();
    let mut deny = rules("deny");
    for rule in ["write_file(*)", "command(*)", "mcp(*)", "execute_url(*)", "read_url(*)"] {
        if !deny.iter().any(|own| own == rule) {
            deny.push(rule.into());
        }
    }
    json!({"permissions": {"ask": rules("ask"), "deny": deny}}).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_prompt_arrives_whole_in_messages_that_fit() {
        assert_eq!(messages("short \"é\"\n"), "{\"event\":\"user\",\"message\":{\"content\":\"short \\\"é\\\"\\n\"}}\n");
        for prompt in ["a line of é\n".repeat(40_000), "é".repeat(300_000), "x".repeat(MESSAGE + 1)] {
            let parts = parts(&prompt);
            assert!(parts.len() > 1 && parts.concat() == prompt);
            let input = messages(&prompt);
            let texts: Vec<String> = input.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()["message"]["content"].as_str().unwrap().to_owned()).collect();
            assert_eq!(texts.len(), parts.len());
            assert!(texts.iter().all(|text| text.len() < 185_000));
            assert!(texts[0].contains("Reply with only OK") && texts.last().unwrap().contains("Now carry out the whole request."));
        }
    }

    #[test]
    fn only_the_answer_to_the_last_message_counts() {
        let result = |status: &str, response: &str, error: &str| json!({"event": "result", "result": {"status": status, "response": response, "error": error}}).to_string();
        let two = [r#"{"event":"init"}"#.to_owned(), result("SUCCESS", "OK\n", ""), "noise".into(), result("SUCCESS", "The review\n", "")].join("\n");
        assert_eq!(answer(&two, 2), Ok("The review".into()));
        assert_eq!(answer(&two, 3), Err("it answered 2 of 3 messages".into()));
        assert_eq!(answer(&result("ERROR", "", "quota used up"), 2), Err("quota used up".into()));
        assert_eq!(answer(&result("CANCELED", "", ""), 1), Err("it ended with CANCELED".into()));
        let step = |state: &str| json!({"event": "step_update", "step_update": {"state": state, "step_type": "agent_response", "text_delta": "Hi"}}).to_string();
        assert_eq!((written_text(step("ACTIVE").as_bytes()), written_text(step("DONE").as_bytes()), written_text(b"noise")), ("Hi".into(), String::new(), String::new()));
    }

    #[test]
    fn the_users_own_limits_stay() {
        let own = json!({"agentMode": "auto", "permissions": {"allow": ["command(*)"], "deny": ["read_file(/secret)", "mcp(*)"], "ask": ["read_url(*)"]}});
        let rules: Value = serde_json::from_str(&read_only(&own)).unwrap();
        assert_eq!(rules, json!({"permissions": {"ask": ["read_url(*)"], "deny": ["read_file(/secret)", "mcp(*)", "write_file(*)", "command(*)", "execute_url(*)", "read_url(*)"]}}));
        assert!(read_only(&Value::Null).contains("write_file(*)"));
    }

    #[cfg(unix)]
    #[test]
    fn a_review_reaches_the_program_and_its_answer_comes_back() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let script = dir.path().join("agy");
        // Answers each message with its size, like the real program does with one result for each.
        let body = "#!/bin/sh\nwhile IFS= read -r line; do echo \"{\\\"event\\\":\\\"result\\\",\\\"result\\\":{\\\"status\\\":\\\"SUCCESS\\\",\\\"response\\\":\\\"${#line}\\\"}}\"; done\n";
        std::fs::write(&script, body).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let cfg = crate::ai::AiConfig {
            provider: crate::ai::AiProvider::AntigravityCli,
            agent_command: script.to_string_lossy().into_owned(),
            allow_agent_reviews: true,
            timeout_secs: 60,
            ..Default::default()
        };
        let prompt = "x".repeat(MESSAGE * 2 + 5);
        let last = messages(&prompt).lines().last().unwrap().len().to_string();
        assert_eq!(crate::ai::call_review_ai(&cfg, &prompt, "."), Ok(last));
        std::fs::write(&script, "#!/bin/sh\necho 'not signed in' >&2\nexit 1\n").unwrap();
        assert!(crate::ai::call_review_ai(&cfg, "hello", ".").unwrap_err().contains("not signed in"));
    }
}
