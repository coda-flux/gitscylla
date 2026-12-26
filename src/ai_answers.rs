//! AI reviews and explanations are kept in a file next to the settings, so that they outlive the app.
//! They can quote code, so on macOS and Linux only the user can read the file. On Windows it has the
//! permissions of its folder, which is in the user's profile.

use crate::session_file_path;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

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
    /// This is a conversation about the repository, which can go on.
    pub(crate) talk: bool,
    /// The files that a conversation names, each with a line or 0.
    pub(crate) files: Vec<(String, usize)>,
}

fn file() -> PathBuf {
    session_file_path().with_file_name("ai-answers.json")
}

pub(crate) fn now() -> u64 {
    std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_secs()
}

/// All kept answers, the newest first.
pub(crate) fn load() -> std::io::Result<Vec<AiAnswer>> {
    match std::fs::read(file()) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

/// Moves a damaged file away. A newer version of the app may understand it.
fn set_aside(path: &Path) -> std::io::Result<()> {
    let copy = |n: u64| path.with_file_name(format!("ai-answers.unreadable-{n}.json"));
    let free = (now()..).find(|n| !copy(*n).exists()).unwrap_or_default();
    std::fs::rename(path, copy(free))
}

/// Changes the kept answers, starting from what another window or copy of the app saved meanwhile.
fn change(edit: impl FnOnce(&mut Vec<AiAnswer>)) -> std::io::Result<()> {
    let path = file();
    let lock = std::fs::File::create(path.with_file_name("ai-answers.lock"))?;
    // Some network drives have no locks. Saving matters more there.
    let _ = lock.lock();
    let mut answers = match load() {
        Ok(answers) => answers,
        Err(error) if matches!(error.kind(), ErrorKind::InvalidData | ErrorKind::UnexpectedEof) => {
            set_aside(&path)?;
            Vec::new()
        }
        // The answers may be fine, so the file stays as it is.
        Err(error) => return Err(error),
    };
    edit(&mut answers);
    // On macOS and Linux, temporary files are private to the user, and stay so under their new name.
    let mut temporary = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(&path))?;
    serde_json::to_writer(temporary.as_file_mut(), &answers)?;
    temporary.persist(path)?;
    Ok(())
}

/// Keeps `answer` and gives it its number.
pub(crate) fn add(answer: &mut AiAnswer) -> std::io::Result<()> {
    let mut kept = answer.clone();
    change(|answers| {
        // The time keeps the number of a deleted answer from being used again.
        kept.id = answers.iter().map(|other| other.id.saturating_add(1)).max().unwrap_or(0).max(now());
        answers.insert(0, kept.clone());
        answers.truncate(MOST);
    })?;
    *answer = kept;
    Ok(())
}

/// Keeps a conversation that went on, in place of its earlier version.
pub(crate) fn replace(answer: &mut AiAnswer) -> std::io::Result<()> {
    // The first version could not be saved.
    if answer.id == 0 {
        return add(answer);
    }
    change(|answers| {
        answers.retain(|other| other.id != answer.id);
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
        assert!(load().unwrap().is_empty());
        for n in 0..MOST + 3 {
            add(&mut answer(&format!("# Answer {n}"))).unwrap();
        }
        let kept = load().unwrap();
        assert_eq!(kept.len(), MOST);
        assert!(kept.windows(2).all(|pair| pair[0].id > pair[1].id));
        assert_eq!(kept[0].subject(), "Answer 52");
        remove(kept[0].id).unwrap();
        assert_eq!(load().unwrap(), kept[1..]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(file()).unwrap().permissions().mode() & 0o077, 0);
        }
    }

    #[test]
    fn damaged_files_are_set_aside_without_replacing_each_other() {
        for damaged in ["[{\"title\": ", "{}", ""] {
            std::fs::write(file(), damaged).unwrap();
            assert!(load().is_err());
            add(&mut answer("new")).unwrap();
            assert_eq!(load().unwrap().len(), 1);
        }
        let names = std::fs::read_dir(file().parent().unwrap()).unwrap().map(|entry| entry.unwrap().file_name());
        assert_eq!(names.filter(|name| name.to_string_lossy().starts_with("ai-answers.unreadable-")).count(), 3);
    }

    #[test]
    fn a_file_that_cannot_be_read_now_is_left_alone() {
        std::fs::create_dir(file()).unwrap();
        let mut unsaved = answer("new");
        assert!(load().is_err() && add(&mut unsaved).is_err() && remove(1).is_err());
        assert!(file().is_dir() && unsaved.id == 0);
    }

    #[test]
    fn answers_added_at_the_same_time_are_all_kept() {
        // Threads have settings of their own in tests, so this checks the lock itself.
        let path = file().with_file_name("ai-answers.lock");
        add(&mut answer("first")).unwrap();
        let held = std::fs::File::open(&path).unwrap();
        held.lock().unwrap();
        assert!(std::fs::File::open(&path).unwrap().try_lock().is_err());
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            drop(held);
        });
        let start = std::time::Instant::now();
        add(&mut answer("second")).unwrap();
        assert!(start.elapsed().as_millis() >= 80, "it waits for the other copy of the app");
        release.join().unwrap();
        assert_eq!(load().unwrap().len(), 2);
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
