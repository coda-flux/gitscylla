//! AI reviews and explanations are kept in a file next to the settings, so that they outlive the app.
//! They can quote code, so only the user can read the file.

use crate::session_file_path;
use std::path::PathBuf;

/// Older answers make room for newer ones.
pub(crate) const MOST: usize = 50;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct AiAnswer {
    pub(crate) id: u64,
    pub(crate) title: String,
    pub(crate) text: String,
    /// What the AI did not see.
    pub(crate) warning: Option<String>,
    /// The folder of the repository that was open.
    pub(crate) repo: String,
    /// Seconds since 1970.
    pub(crate) at: u64,
}

fn file() -> PathBuf {
    session_file_path().with_file_name("ai-answers.json")
}

pub(crate) fn now() -> u64 {
    std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs()
}

/// All kept answers, the newest first.
pub(crate) fn load() -> Vec<AiAnswer> {
    read().unwrap_or_default()
}

/// Nothing means that there is a file but it cannot be understood.
fn read() -> Option<Vec<AiAnswer>> {
    match std::fs::read(file()) {
        Ok(bytes) => serde_json::from_slice(&bytes).ok(),
        Err(error) => (error.kind() == std::io::ErrorKind::NotFound).then(Vec::new),
    }
}

/// Changes the kept answers, starting from what another window may have saved meanwhile.
fn change(edit: impl FnOnce(&mut Vec<AiAnswer>)) -> std::io::Result<()> {
    let path = file();
    let mut answers = match read() {
        Some(answers) => answers,
        None => {
            // Never write over answers that a newer version may understand.
            std::fs::rename(&path, path.with_file_name(format!("ai-answers.unreadable-{}.json", now())))?;
            Vec::new()
        }
    };
    edit(&mut answers);
    // Temporary files are private to the user, and stay so under their new name.
    let mut temporary = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(&path))?;
    serde_json::to_writer(temporary.as_file_mut(), &answers)?;
    temporary.persist(path)?;
    Ok(())
}

/// Keeps `answer` and gives it its number.
pub(crate) fn add(answer: &mut AiAnswer) -> std::io::Result<()> {
    change(|answers| {
        // The time keeps the number of a deleted answer from being used again.
        answer.id = answers.iter().map(|kept| kept.id + 1).max().unwrap_or(0).max(now());
        answers.insert(0, answer.clone());
        answers.truncate(MOST);
    })
}

pub(crate) fn remove(id: u64) -> std::io::Result<()> {
    change(|answers| answers.retain(|answer| answer.id != id))
}

impl AiAnswer {
    /// The first line of the text, which says what the answer is about.
    pub(crate) fn subject(&self) -> &str {
        let line = self.text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default();
        line.trim().trim_start_matches('#').trim_start()
    }

    /// Such as “app · 2 hours ago”.
    pub(crate) fn origin(&self, now: u64) -> String {
        let age = age(now.saturating_sub(self.at));
        if self.repo.is_empty() { age } else { format!("{} · {age}", crate::git::name(&self.repo)) }
    }
}

fn age(seconds: u64) -> String {
    let (count, unit) = match seconds {
        0..60 => return "just now".into(),
        60..3600 => (seconds / 60, "minute"),
        3600..86_400 => (seconds / 3600, "hour"),
        _ => (seconds / 86_400, "day"),
    };
    format!("{count} {unit}{} ago", if count == 1 { "" } else { "s" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(text: &str) -> AiAnswer {
        AiAnswer { title: "Review".into(), text: text.into(), at: 1000, ..Default::default() }
    }

    #[test]
    fn the_newest_answers_are_kept_in_a_private_file() {
        assert!(load().is_empty());
        for n in 0..MOST + 3 {
            add(&mut answer(&format!("# Answer {n}"))).unwrap();
        }
        let kept = load();
        assert_eq!(kept.len(), MOST);
        assert!(kept.windows(2).all(|pair| pair[0].id > pair[1].id));
        assert_eq!(kept[0].subject(), "Answer 52");
        remove(kept[0].id).unwrap();
        assert_eq!(load(), kept[1..]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(file()).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        std::fs::write(file(), "[{\"title\": ").unwrap();
        assert!(load().is_empty());
        add(&mut answer("new")).unwrap();
        assert_eq!(load().len(), 1);
        let names = std::fs::read_dir(file().parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name());
        assert!(names.into_iter().any(|name| name.to_string_lossy().starts_with("ai-answers.unreadable-")));
    }

    #[test]
    fn answers_say_where_and_when_they_were_made() {
        let mut answer = answer("\n## About `x`\n\ntext");
        assert_eq!(answer.subject(), "About `x`");
        assert_eq!(answer.origin(900), "just now");
        assert_eq!(answer.origin(1060), "1 minute ago");
        answer.repo = "/code/app".into();
        assert_eq!(answer.origin(1000 + 7200), "app · 2 hours ago");
        assert_eq!(answer.origin(1000 + 86_400 * 9), "app · 9 days ago");
    }
}
