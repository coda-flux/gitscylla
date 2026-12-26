//! Reads the settings file. What cannot be read is reported and kept in a copy, never silently lost.

use crate::{session_file_path, Session};
use serde::Deserialize;
use serde_json::Value;

impl Session {
    pub(crate) fn load() -> Self {
        let path = session_file_path();
        let bytes = match std::fs::read(&path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            read => read.unwrap_or_default(),
        };
        let mut session = serde_json::from_slice(&bytes).unwrap_or_else(|_| recover(&path, &bytes));
        session.preferences.ai.raise_old_limits();
        session
    }
}

/// Keeps a copy of the file, and then saves the part of it that can be read.
fn recover(path: &std::path::Path, bytes: &[u8]) -> Session {
    let seconds = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs();
    let copy = path.with_file_name(format!("session.unreadable-{seconds}.json"));
    // A file that may not be read can still be moved. If neither works, saving over it fails as well.
    let kept = std::fs::copy(path, &copy).is_ok() || std::fs::rename(path, &copy).is_ok();
    let (mut session, lost) = match serde_json::from_slice(bytes) {
        Ok(saved @ Value::Object(_)) => {
            let mut readable = Value::Object(Default::default());
            let mut lost = Vec::new();
            merge(&mut readable, "", saved, &mut lost);
            (Session::deserialize(readable).unwrap_or_default(), lost)
        }
        _ => (Session::default(), Vec::new()),
    };
    let what = match lost.as_slice() {
        [] => "The settings file is damaged, so the default settings are used.".to_owned(),
        few if few.len() <= 3 => format!("These settings could not be read and were reset: {}.", few.join(", ")),
        all => format!("{} settings could not be read and were reset.", all.len()),
    };
    let where_ = if kept { format!(" The old file is kept as {}.", copy.display()) } else { " The old file could not be copied.".into() };
    if kept {
        let _ = session.write(); // A later save says so if this one failed.
    }
    session.load_problem = Some(what + &where_);
    session
}

/// Adds every part of `saved` that the app understands to the object or list at `at`.
fn merge(whole: &mut Value, at: &str, saved: Value, lost: &mut Vec<String>) {
    let readable = |whole: &Value| Session::deserialize(whole).is_ok();
    let name_of = |place: &str| place.trim_start_matches('/').replace('/', ".");
    match saved {
        Value::Object(fields) => {
            for (name, value) in fields {
                let place = format!("{at}/{}", name.replace('~', "~0").replace('/', "~1"));
                let empty = match &value {
                    Value::Object(_) => Some(Value::Object(Default::default())),
                    Value::Array(_) => Some(Value::Array(Vec::new())),
                    _ => None,
                };
                let fits = |whole: &mut Value, value: Value| {
                    if let Some(object) = whole.pointer_mut(at).and_then(Value::as_object_mut) {
                        object.insert(name.clone(), value);
                    }
                    let fits = readable(whole);
                    if !fits {
                        if let Some(object) = whole.pointer_mut(at).and_then(Value::as_object_mut) {
                            object.remove(&name);
                        }
                    }
                    fits
                };
                if fits(whole, value.clone()) {
                    continue;
                }
                if empty.is_some_and(|empty| fits(whole, empty)) {
                    merge(whole, &place, value, lost);
                } else {
                    lost.push(name_of(&place));
                }
            }
        }
        Value::Array(items) => {
            let all = items.len();
            let mut kept = 0;
            for item in items {
                if let Some(list) = whole.pointer_mut(at).and_then(Value::as_array_mut) {
                    list.push(item);
                }
                if readable(whole) {
                    kept += 1;
                } else if let Some(list) = whole.pointer_mut(at).and_then(Value::as_array_mut) {
                    list.pop();
                }
            }
            if kept < all {
                lost.push(format!("{} ({} of {all})", name_of(at), all - kept));
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::AiProvider;
    use serde_json::json;

    fn copies() -> Vec<std::path::PathBuf> {
        let folder = session_file_path();
        let files = std::fs::read_dir(folder.parent().unwrap()).unwrap().map(|entry| entry.unwrap().path());
        files.filter(|path| path.to_string_lossy().contains("unreadable")).collect()
    }

    fn save(value: &Value) {
        std::fs::write(session_file_path(), value.to_string()).unwrap();
    }

    #[test]
    fn one_unknown_value_does_not_reset_the_other_settings() {
        assert!(Session::load().load_problem.is_none(), "a first start is not a problem");
        let mut session = Session { paths: vec!["/a".into(), "/b".into()], active: "/b".into(), ..Default::default() };
        session.preferences.tab_size = 7;
        let ai = &mut session.preferences.ai;
        ai.select_provider(AiProvider::Anthropic);
        ai.api_key = "anthropic-key".into();
        ai.select_provider(AiProvider::OpenAi);
        ai.api_key = "openai-key".into();
        session.write().unwrap();
        assert!(Session::load().load_problem.is_none() && copies().is_empty());

        let mut saved = serde_json::to_value(&session).unwrap();
        saved["pull_mode"] = json!("from the future");
        saved["paths"] = json!(["/a", 5, "/b"]);
        saved["window_bounds"] = json!({"x": "wide"});
        saved["preferences"]["ai"]["other_providers"]["Future/AI"] = json!({"api_key": "x"});
        save(&saved);
        let original = std::fs::read(session_file_path()).unwrap();

        let loaded = Session::load();
        assert_eq!((loaded.paths.as_slice(), loaded.active.as_str()), (&["/a".to_string(), "/b".into()][..], "/b"));
        assert_eq!(loaded.preferences.tab_size, 7);
        let mut ai = loaded.preferences.ai.clone();
        assert_eq!((ai.provider, ai.api_key.as_str()), (AiProvider::OpenAi, "openai-key"));
        ai.select_provider(AiProvider::Anthropic);
        assert_eq!(ai.api_key, "anthropic-key");
        let problem = loaded.load_problem.unwrap();
        assert!(problem.contains("4 settings could not be read"), "{problem}");
        let [copy] = copies().try_into().unwrap();
        assert!(problem.contains(copy.to_str().unwrap()), "{problem}");
        assert_eq!(std::fs::read(&copy).unwrap(), original);

        // The rest was saved, so the next start is normal and makes no second copy.
        let again = Session::load();
        assert!(again.load_problem.is_none() && again.preferences.tab_size == 7);
        assert_eq!(copies().len(), 1);
    }

    #[test]
    fn the_settings_that_were_reset_are_named() {
        let mut saved = serde_json::to_value(Session::default()).unwrap();
        saved["preferences"]["ai"]["provider"] = json!("Future");
        save(&saved);
        let problem = Session::load().load_problem.unwrap();
        assert!(problem.contains("reset: preferences.ai.provider. The old file is kept as"), "{problem}");
    }

    #[test]
    fn a_damaged_file_is_kept() {
        for damaged in ["{\"paths\": [\"/a\"], \"act", "[1]", ""] {
            std::fs::write(session_file_path(), damaged).unwrap();
            let session = Session::load();
            assert!(session.paths.is_empty() && session.load_problem.unwrap().contains("damaged"));
            let [copy] = copies().try_into().unwrap();
            assert_eq!(std::fs::read_to_string(&copy).unwrap(), damaged);
            std::fs::remove_file(copy).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_without_permission_is_moved_aside() {
        use std::os::unix::fs::PermissionsExt;
        save(&json!({"paths": ["/a"], "active": ""}));
        std::fs::set_permissions(session_file_path(), std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(Session::load().load_problem.is_some());
        let [copy] = copies().try_into().unwrap();
        std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(std::fs::read_to_string(copy).unwrap().contains("/a"));
    }

    #[test]
    fn old_default_limits_are_raised_once() {
        let limits = || {
            let ai = Session::load().preferences.ai;
            (ai.timeout_secs, ai.max_tokens)
        };
        save(&json!({"preferences": {"ai": {"timeout_secs": 60, "max_tokens": 4096}}}));
        assert_eq!(limits(), (300, 16_384));
        save(&json!({"preferences": {"ai": {"timeout_secs": 90, "max_tokens": 131_072}}}));
        assert_eq!(limits(), (90, 131_072), "chosen values stay");
        let mut session = Session::load();
        (session.preferences.ai.timeout_secs, session.preferences.ai.max_tokens) = (60, 4096);
        session.write().unwrap();
        assert_eq!(limits(), (60, 4096), "the old values can still be chosen");
    }
}
