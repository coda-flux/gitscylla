//! How much of a diff is sent to the AI, and what the user is told when that is not all of it.

use crate::ai::{self, AiConfig, AiProvider, StatusReporter};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

/// Bytes for the parts of a prompt that are not the diff, when nothing about the model has to be asked.
const SMALL: usize = 6_000;
/// A coding agent adds its own instructions and tools, and gives no limit for its answer.
const AGENT_RESERVE: u64 = 48_000;

/// Context sizes, in tokens, that providers reported: by provider and endpoint, then by model.
type Reported = BTreeMap<(AiProvider, String), HashMap<String, u64>>;
static REPORTED: Mutex<Option<Reported>> = Mutex::new(None);

fn reported<T>(read: impl FnOnce(&mut Reported) -> T) -> T {
    read(REPORTED.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get_or_insert_default())
}

fn key(cfg: &AiConfig) -> (AiProvider, String) {
    (cfg.provider, cfg.endpoint.trim().to_owned())
}

/// The size of `model`, which may be written without its version or tag.
fn pick(sizes: &HashMap<String, u64>, model: &str) -> Option<u64> {
    let model = model.trim();
    if model.is_empty() {
        return None;
    }
    // The smallest is the safe choice between several versions.
    sizes.get(model).copied().or_else(|| sizes.iter().filter(|(id, _)| id.starts_with(model)).map(|(_, size)| *size).min())
}

/// The context sizes in a list of models. Servers use many names for it, and some leave it out.
fn sizes(body: &str) -> HashMap<String, u64> {
    // What a server has loaded counts for more than what the model could do.
    const FIELDS: [&str; 10] = [
        "/loaded_context_length", "/top_provider/context_length", "/context_length", "/context_window", "/max_model_len", "/max_input_tokens",
        "/inputTokenLimit", "/max_context_length", "/meta/n_ctx", "/max_context_window",
    ];
    let parsed: Value = serde_json::from_str(body).unwrap_or_default();
    let list = parsed.get("data").or_else(|| parsed.get("models")).and_then(Value::as_array);
    let mut found = HashMap::new();
    for item in list.into_iter().flatten() {
        let name = ["id", "slug", "name", "model"].iter().find_map(|field| item.get(field)?.as_str());
        let size = FIELDS.iter().find_map(|field| item.pointer(field)?.as_u64().filter(|size| *size > 0));
        if let (Some(name), Some(size)) = (name, size) {
            found.insert(name.strip_prefix("models/").unwrap_or(name).to_owned(), size);
        }
    }
    found
}

/// Keeps the context sizes of a list of models that was just loaded.
pub fn remember(cfg: &AiConfig, body: &str) {
    reported(|all| all.insert(key(cfg), sizes(body)));
}

fn codex_sizes() -> HashMap<String, u64> {
    let home = ai::codex_home();
    let mut found = sizes(&std::fs::read_to_string(home.join("models_cache.json")).unwrap_or_default());
    // Without a chosen model, Codex uses the one from its own settings.
    if let Some(size) = ai::read_toml_model_field(&home.join("config.toml")).and_then(|model| pick(&found, &model)) {
        found.insert(CODEX_DEFAULT.into(), size);
    }
    found
}
const CODEX_DEFAULT: &str = "(default)";

/// What the provider said about the chosen model, without asking it now.
fn known(cfg: &AiConfig) -> Option<u64> {
    let model = if cfg.provider == AiProvider::CodexCli && cfg.model.trim().is_empty() { CODEX_DEFAULT } else { &cfg.model };
    reported(|all| {
        let sizes = match cfg.provider {
            // Codex keeps its list in a file.
            AiProvider::CodexCli => all.entry(key(cfg)).or_insert_with(codex_sizes),
            _ => all.get(&key(cfg))?,
        };
        pick(sizes, model)
    })
}

/// For models whose provider does not tell. The numbers are from the documentation of OpenAI and Google.
fn assumed(cfg: &AiConfig) -> u64 {
    const DOCUMENTED: [(&str, u64); 7] = [
        ("gpt-4.1", 1_047_576), ("gpt-4o", 128_000), ("gpt-5.4-mini", 272_000), ("gpt-5.5", 922_000), ("gpt-5.6", 922_000), ("gpt-6", 922_000), ("gemini", 1_048_576),
    ];
    let mut model = cfg.model.trim().to_lowercase();
    if model.is_empty() && cfg.provider == AiProvider::AntigravityCli {
        model = crate::agy::own_model().to_lowercase();
    }
    if model.ends_with("[1m]") {
        return 1_000_000;
    }
    if cfg.provider == AiProvider::OpenAiCompatible {
        // A local server often has less room than the model itself.
        return 64_000;
    }
    if let Some((_, size)) = DOCUMENTED.iter().find(|(name, _)| model.starts_with(name)) {
        return *size;
    }
    if cfg.provider == AiProvider::ClaudeCode || model.starts_with("claude") { 200_000 } else { 128_000 }
}

/// Asks the provider for the context size, once for a hosted one. Nothing is sent but the usual key.
fn ask(cfg: &AiConfig, status: Option<&StatusReporter>) -> Option<u64> {
    let local = cfg.provider == AiProvider::OpenAiCompatible;
    if cfg.provider.is_agent() || (!local && reported(|all| all.contains_key(&key(cfg)))) {
        return known(cfg);
    }
    ai::report_status(status, "Checking how much the model can read…");
    let headers = ai::model_headers(cfg).ok()?;
    let get = |url: &str| ai::get_json_curl(url, &headers, cfg.effective_timeout_secs().min(10)).ok();
    if let Some(body) = get(&ai::models_list_url(cfg.provider, &cfg.endpoint)) {
        // An error is no answer, so it is asked again next time.
        if ai::parse_models_list(cfg.provider, &body).is_ok() {
            remember(cfg, &body);
        }
    }
    if !local || known(cfg).is_some() {
        return known(cfg);
    }
    let root = ai::server_root(&cfg.endpoint);
    // Ollama tells the size only for loaded models, and drops what does not fit without an error.
    let running = || get(&format!("{root}/api/ps")).filter(|body| serde_json::from_str::<Value>(body).is_ok_and(|reply| reply["models"].is_array()));
    if let Some(mut body) = running() {
        if pick(&sizes(&body), &cfg.model).is_none() {
            ai::report_status(status, format!("Loading {}…", cfg.model.trim()));
            // Without a prompt this only loads the model, which the request itself would do anyway.
            let load = serde_json::json!({"model": cfg.model.trim()}).to_string();
            let _ = ai::post_json_curl(&format!("{root}/api/generate"), &headers, &load, cfg.effective_timeout_secs());
            body = running().unwrap_or_default();
        }
        remember(cfg, &body);
    } else if let Some(body) = get(&format!("{root}/api/v0/models")) {
        // LM Studio
        remember(cfg, &body);
    }
    known(cfg)
}

/// Bytes that fit in a prompt, with room left for the answer. Code takes about 3 bytes for each token,
/// so 2.5 leaves a margin.
fn room(cfg: &AiConfig, context: u64) -> usize {
    let answer = if cfg.provider.is_agent() { AGENT_RESERVE } else { u64::from(cfg.effective_max_tokens()) };
    ((context - answer.min(context / 4)) * 5 / 2) as usize
}

/// Bytes that a tool accepts in one prompt, whatever its model can take. Both refuse a longer one.
fn accepted(cfg: &AiConfig) -> usize {
    match cfg.provider {
        AiProvider::CodexCli => 1_048_576,
        AiProvider::ClaudeCode => 10_000_000,
        _ => usize::MAX,
    }
}

/// Bytes for one request of an AI merge. Several can follow in the same conversation.
pub fn merge_limit(cfg: &AiConfig, status: Option<&StatusReporter>) -> usize {
    let limit = match cfg.diff_limit() {
        Some(limit) => limit,
        None => room(cfg, ask(cfg, status).unwrap_or_else(|| assumed(cfg))) * 2 / 5,
    };
    limit.min(accepted(cfg) / 5 * 2).clamp(16_000, 10_000_000)
}

/// Builds a prompt with as much of `diff` as may be sent, and a warning if that is not all of it.
pub fn fit(cfg: &AiConfig, diff: &str, status: Option<&StatusReporter>, build: impl Fn(&str) -> String) -> (String, Option<String>) {
    let rest = build("").len() + 500; // The note about a cut takes space too.
    let small = diff.len() + rest <= SMALL;
    let model = || match cfg.model.trim() {
        "" => "its default model".to_owned(),
        model => model.to_owned(),
    };
    let (mut limit, mut advice) = match cfg.diff_limit() {
        Some(limit) => (limit, "To send more, choose Auto or a larger Max Diff Size in Preferences → AI.".to_owned()),
        None if small => (usize::MAX, String::new()),
        None => {
            let told = ask(cfg, status);
            let context = told.unwrap_or_else(|| assumed(cfg));
            let tokens = thousands(context);
            let advice = match told {
                Some(_) => format!("That is about what {} can take at once ({tokens} tokens). To send more, choose a model with a larger context in Preferences → AI.", model()),
                None => format!(
                    "{} does not tell how much {} can take, so {tokens} tokens were assumed. If it can take more, set a larger Max Diff Size in Preferences → AI.",
                    cfg.provider.label(),
                    model(),
                ),
            };
            (room(cfg, context).saturating_sub(rest).max(2_000), advice)
        }
    };
    let accepted = accepted(cfg).saturating_sub(rest).max(2_000);
    if accepted < limit {
        limit = accepted;
        advice = format!("{} accepts no longer prompt. To send more, choose another provider in Preferences → AI.", cfg.provider.label());
    }
    if diff.len() > limit {
        let end = diff.floor_char_boundary(limit);
        // A whole number of lines, unless a single line is very long.
        let end = diff[..end].rfind('\n').map(|line| line + 1).filter(|line| *line > end / 2).unwrap_or(end);
        let missing = missing(diff, end);
        let prompt = build(&format!("{}\n[The diff was cut here to fit.{missing} Do not guess what the missing part contains.]", &diff[..end]));
        let percent = end * 100 / diff.len();
        let warning = format!("This diff was too large to send whole. The AI saw only the first {} of {} ({percent}%).{missing} {advice}", size(end), size(diff.len()));
        return (prompt, Some(warning));
    }
    let prompt = build(diff);
    // These servers often drop what does not fit and answer as if nothing happened.
    let warning = (cfg.provider == AiProvider::OpenAiCompatible && cfg.diff_limit().is_some() && !small)
        .then(|| ask(cfg, status))
        .flatten()
        .filter(|context| prompt.len() > room(cfg, *context))
        .map(|context| {
            format!(
                "This diff may be larger than {} can take at once ({} tokens). The server may have left out part of it without saying so. Choose Auto for Max Diff Size in Preferences → AI to send only what fits.",
                model(),
                thousands(context),
            )
        });
    (prompt, warning)
}

/// Names the files that are not, or not completely, in the first `end` bytes.
fn missing(diff: &str, end: usize) -> String {
    const HEADER: &str = "diff --git ";
    let starts: Vec<usize> = diff.match_indices(HEADER).map(|(at, _)| at).filter(|at| *at == 0 || diff.as_bytes()[at - 1] == b'\n').collect();
    let name = |at: usize| {
        let line = diff[at + HEADER.len()..].lines().next().unwrap_or_default();
        line.rsplit_once(" b/").or_else(|| line.rsplit_once(" \"b/")).map_or(line, |(_, name)| name).trim_end_matches('"').to_owned()
    };
    let unseen: Vec<String> = starts.iter().filter(|at| **at >= end).map(|at| name(*at)).collect();
    let part = starts.iter().rfind(|at| **at < end).filter(|_| !starts.contains(&end)).map(|at| name(*at));
    match (part, unseen.is_empty()) {
        (None, true) => String::new(),
        (Some(part), true) => format!(" Left out: the end of {part}."),
        (None, false) => format!(" Left out: {}.", ai::name_some(&unseen, "file")),
        (Some(part), false) => format!(" Left out: the end of {part}, and all of {}.", ai::name_some(&unseen, "file")),
    }
}

pub fn size(bytes: usize) -> String {
    match bytes {
        0..=999 => format!("{bytes} bytes"),
        1_000..=999_499 => format!("{} KB", (bytes + 500) / 1_000),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

/// What Auto means for the chosen model, for the settings.
pub fn describe_auto(cfg: &AiConfig) -> String {
    let model = match cfg.model.trim() {
        "" => "the default model",
        model => model,
    };
    let most = |context| size(room(cfg, context).min(accepted(cfg)));
    match known(cfg) {
        Some(context) => format!("Auto sends up to about {}, because {model} has a context of {} tokens.", most(context), thousands(context)),
        None if cfg.provider.is_agent() || reported(|all| all.contains_key(&key(cfg))) => {
            let context = assumed(cfg);
            format!("Auto sends up to about {}. {} does not tell the context size of {model}, so {} tokens are assumed.", most(context), cfg.provider.label(), thousands(context))
        }
        None => "Auto uses the context size of the chosen model. It is looked up when it is first needed, or when you fetch the models.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_server::TestServer;

    fn config(provider: AiProvider, endpoint: &str, model: &str) -> AiConfig {
        AiConfig { provider, endpoint: endpoint.into(), model: model.into(), api_key: "k".into(), timeout_secs: 5, max_tokens: 1_000, ..AiConfig::default() }
    }

    fn patch(files: usize) -> String {
        (0..files).map(|n| format!("diff --git a/f{n}.rs b/f{n}.rs\n{}", "+line of code\n".repeat(1_000))).collect()
    }

    #[test]
    fn every_provider_reports_its_context_size_in_its_own_way() {
        let cases = [
            (r#"{"data":[{"id":"m","max_input_tokens":1000000}]}"#, 1_000_000),
            (r#"{"models":[{"name":"models/m","inputTokenLimit":1048576}]}"#, 1_048_576),
            (r#"{"data":[{"id":"m","context_length":200000,"top_provider":{"context_length":128000}}]}"#, 128_000),
            (r#"{"data":[{"id":"m","max_context_length":131072,"loaded_context_length":8192}]}"#, 8_192),
            (r#"{"data":[{"id":"m","max_model_len":32768}]}"#, 32_768),
            (r#"{"models":[{"name":"m:latest","model":"m:latest","context_length":4096}]}"#, 4_096),
            (r#"{"models":[{"slug":"m","context_window":272000,"max_context_window":872000}]}"#, 272_000),
        ];
        for (body, expected) in cases {
            assert_eq!(pick(&sizes(body), "m"), Some(expected), "{body}");
        }
        for body in [r#"{"data":[{"id":"m"}]}"#, r#"{"data":[{"id":"m","max_input_tokens":0}]}"#, "<html>", ""] {
            assert_eq!(pick(&sizes(body), "m"), None, "{body}");
        }
        assert_eq!(pick(&sizes(cases[0].0), ""), None, "no model is chosen");
    }

    #[test]
    fn auto_follows_the_model_and_asks_a_hosted_provider_once() {
        let server = TestServer::with_routes(&[("/v1/models", r#"{"data":[{"id":"small","max_input_tokens":20000},{"id":"big","max_input_tokens":1000000}]}"#)]);
        let mut cfg = config(AiProvider::Anthropic, &format!("{}/v1", server.url), "small");
        assert!(describe_auto(&cfg).contains("looked up when"));
        let diff = patch(10);
        let (prompt, warning) = fit(&cfg, &diff, None, |diff| format!("Review:\n{diff}"));
        let warning = warning.unwrap();
        assert!(prompt.len() <= room(&cfg, 20_000) && prompt.len() > 40_000, "{}", prompt.len());
        for text in ["first 47 KB of 140 KB (33%)", "the end of f3.rs, and all of f4.rs, f5.rs, f6.rs and 3 more files", "small can take at once (20,000 tokens)"] {
            assert!(warning.contains(text), "{warning}");
        }
        assert!(prompt.contains("The diff was cut here to fit. Left out: the end of f3.rs"));
        assert!(describe_auto(&cfg).contains("48 KB"), "{}", describe_auto(&cfg));
        cfg.model = "big".into();
        let (prompt, warning) = fit(&cfg, &diff, None, str::to_owned);
        assert!(prompt == diff && warning.is_none());
        // A model that is not in the list is not claimed to be known.
        cfg.model = "claude-new".into();
        let (_, warning) = fit(&cfg, &patch(50), None, str::to_owned);
        assert!(warning.unwrap().contains("Anthropic does not tell how much claude-new can take, so 200,000 tokens were assumed."));
        assert_eq!(server.hits("/v1/models"), 1);
    }

    #[test]
    fn a_chosen_size_is_used_without_asking() {
        let server = TestServer::with_routes(&[]);
        let mut cfg = config(AiProvider::OpenAi, &server.url, "gpt-6");
        cfg.max_diff_size = Some(20_000);
        let (_, warning) = fit(&cfg, &patch(2), None, str::to_owned);
        let warning = warning.unwrap();
        assert!(warning.contains("Left out: the end of f1.rs.") && warning.contains("larger Max Diff Size"), "{warning}");
        cfg.max_diff_size = Some(0);
        let diff = patch(200);
        assert_eq!(fit(&cfg, &diff, None, str::to_owned), (diff, None));
        assert!(server.requests().is_empty());
    }

    #[test]
    fn a_cut_never_splits_a_character_and_small_diffs_ask_nothing() {
        let server = TestServer::with_routes(&[]);
        let mut cfg = config(AiProvider::OpenAiCompatible, &format!("{}/v1", server.url), "m");
        assert_eq!(fit(&cfg, "+x\n", None, str::to_owned), ("+x\n".into(), None));
        assert!(server.requests().is_empty());
        cfg.max_diff_size = Some(4_001);
        let (prompt, warning) = fit(&cfg, &"é".repeat(5_000), None, str::to_owned);
        assert!(prompt.starts_with(&"é".repeat(2_000)) && warning.unwrap().contains("4 KB of 10 KB (40%). To send"));
    }

    #[test]
    fn ollama_is_asked_what_it_really_loaded() {
        let list = r#"{"data":[{"id":"m:latest"}]}"#;
        let server = TestServer::with_routes(&[("/v1/models", list), ("/api/ps", r#"{"models":[{"name":"m:latest","context_length":4096}]}"#)]);
        let mut cfg = config(AiProvider::OpenAiCompatible, &format!("{}/v1", server.url), "m");
        let (prompt, warning) = fit(&cfg, &patch(3), None, str::to_owned);
        assert!(prompt.len() < 8_000 && warning.unwrap().contains("4,096 tokens"));
        assert_eq!(server.hits("/api/generate"), 0);
        // More than fits is sent when the user wants that, but not silently.
        cfg.max_diff_size = Some(0);
        let (prompt, warning) = fit(&cfg, &patch(3), None, str::to_owned);
        assert!(prompt == patch(3) && warning.unwrap().contains("without saying so"));
        // A model that is not loaded yet is loaded first, without any text.
        server.route("/api/ps", 200, r#"{"models":[]}"#);
        fit(&cfg, &patch(3), None, str::to_owned);
        let load = server.requests().into_iter().find(|request| request.starts_with("POST /api/generate")).unwrap();
        assert!(load.ends_with(r#"{"model":"m"}"#), "{load}");
    }

    #[test]
    fn a_silent_provider_gets_a_documented_or_careful_size() {
        let size = |provider, model: &str| assumed(&config(provider, "", model));
        assert_eq!(size(AiProvider::OpenAi, "gpt-6.2-sol"), 922_000);
        assert_eq!(size(AiProvider::OpenAi, "something-new"), 128_000);
        assert_eq!(size(AiProvider::AntigravityCli, "gemini-4-carbon-high"), 1_048_576);
        assert_eq!(size(AiProvider::ClaudeCode, ""), 200_000);
        assert_eq!(size(AiProvider::ClaudeCode, "opus[1m]"), 1_000_000);
        assert!(describe_auto(&config(AiProvider::ClaudeCode, "", "")).contains("does not tell the context size of the default model"));
    }

    #[test]
    fn a_tool_never_gets_a_longer_prompt_than_it_accepts() {
        let diff = format!("diff --git a/big b/big\n{}", "+line\n".repeat(400_000));
        let mut cfg = config(AiProvider::CodexCli, "", "");
        for size in [Some(0), Some(5_000_000)] {
            cfg.max_diff_size = size;
            let (prompt, warning) = fit(&cfg, &diff, None, |diff| format!("Review this:\n{diff}"));
            assert!(prompt.len() > 1_000_000 && prompt.len() <= 1_048_576);
            assert!(warning.unwrap().contains("accepts no longer prompt"));
        }
        assert!(merge_limit(&cfg, None) < 500_000);
        cfg.provider = AiProvider::ClaudeCode;
        assert!(fit(&cfg, &diff, None, str::to_owned).1.is_none());
    }
}
