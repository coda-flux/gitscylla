//! Strictly read-only GitLab integration (Phase 1: account connection & project detection).
//!
//! Safety guarantees:
//! - Only HTTP `GET` requests are ever issued against the configured GitLab API.
//! - Personal Access Tokens (`read_api` scope) are stored in the macOS Keychain,
//!   never serialized into `session.json` or passed as visible CLI arguments.
//! - No network requests are made unless the user explicitly configures a token
//!   or clicks "Test Connection".

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const DEFAULT_SERVER_URL: &str = "https://gitlab.com";
const KEYCHAIN_SERVICE: &str = "com.gitscylla.gitlab.readonly";
const DEFAULT_TIMEOUT_SECS: u64 = 15;
pub const PROJECT_CACHE_TTL: Duration = Duration::from_secs(300);

fn default_server_url() -> String {
    DEFAULT_SERVER_URL.to_string()
}

/// Persisted GitLab preferences (stored in `session.json`).
/// Deliberately omits the Personal Access Token, which lives only in macOS Keychain.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitLabConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_server_url")]
    pub server_url: String,
    #[serde(default)]
    pub connected_username: Option<String>,
    #[serde(default)]
    pub connected_name: Option<String>,
}

impl Default for GitLabConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            server_url: default_server_url(),
            connected_username: None,
            connected_name: None,
        }
    }
}

/// Authenticated GitLab user returned by `GET /api/v4/user`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabUser {
    pub id: u64,
    pub username: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub web_url: String,
}

/// GitLab project metadata returned by `GET /api/v4/projects/:id`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct GitLabProject {
    pub id: u64,
    pub name: String,
    pub path_with_namespace: String,
    #[serde(default)]
    pub web_url: String,
    #[serde(default)]
    pub default_branch: Option<String>,
    #[serde(default)]
    pub visibility: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub open_issues_count: Option<u64>,
}

/// A local Git remote that matches the configured GitLab server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedRemote {
    pub remote_name: String,
    pub remote_url: String,
    pub host: String,
    pub project_path: String,
}

/// Runtime state of GitLab project detection for the currently open repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GitLabRepoState {
    #[default]
    NotConfigured,
    NoMatchingRemote,
    Detecting(DetectedRemote),
    Connected {
        remote: DetectedRemote,
        project: GitLabProject,
    },
    Error {
        remote: DetectedRemote,
        message: String,
    },
}

/// Simple in-memory TTL cache for fetched GitLab projects.
#[derive(Default)]
pub struct GitLabProjectCache {
    entries: HashMap<(String, String), (Instant, GitLabProject)>,
}

impl GitLabProjectCache {
    pub fn get(&self, server_url: &str, project_path: &str, ttl: Duration) -> Option<GitLabProject> {
        let key = (server_url.to_lowercase(), project_path.to_lowercase());
        self.entries.get(&key).and_then(|(ts, project)| {
            if ts.elapsed() < ttl {
                Some(project.clone())
            } else {
                None
            }
        })
    }

    pub fn insert(&mut self, server_url: &str, project_path: &str, project: GitLabProject) {
        let key = (server_url.to_lowercase(), project_path.to_lowercase());
        self.entries.insert(key, (Instant::now(), project));
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Normalize a user-supplied GitLab server URL (e.g. `gitlab.example.com/` -> `https://gitlab.example.com`).
pub fn normalize_server_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Ok(DEFAULT_SERVER_URL.to_string());
    }
    let with_scheme = if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let rest = with_scheme
        .strip_prefix("https://")
        .or_else(|| with_scheme.strip_prefix("http://"))
        .ok_or_else(|| "Server URL must start with https:// or http://".to_string())?;
    let host_port = rest.split('/').next().unwrap_or("").trim();
    if host_port.is_empty() || host_port.contains(char::is_whitespace) {
        return Err("Enter a valid GitLab server URL (for example https://gitlab.com)".into());
    }
    if with_scheme.starts_with("http://") {
        let host = host_port
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if host != "localhost" && host != "127.0.0.1" && host != "::1" {
            return Err("Use https:// for remote GitLab servers".into());
        }
    }
    Ok(with_scheme)
}

/// Extract a lowercase hostname (without userinfo or port) from a URL or Git remote.
pub fn extract_host(url: &str) -> Option<String> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
        .or_else(|| trimmed.strip_prefix("git://"))
    {
        let authority = rest.split('/').next()?;
        let host_port = authority.rsplit('@').next()?;
        let host = if host_port.starts_with('[') {
            host_port.split(']').next()?.trim_start_matches('[')
        } else {
            host_port.split(':').next()?
        };
        let host = host.trim().to_ascii_lowercase();
        if host.is_empty() {
            None
        } else {
            Some(host)
        }
    } else if let Some((left, _right)) = trimmed.split_once(':') {
        // SCP-like SSH syntax: git@gitlab.com:group/repo.git
        if left.contains('/') {
            return None;
        }
        let host = left.rsplit('@').next()?.trim().to_ascii_lowercase();
        if host.is_empty() {
            None
        } else {
            Some(host)
        }
    } else {
        None
    }
}

/// Parse a Git remote URL (SSH or HTTPS) into `(host, project_path)` where `project_path`
/// preserves nested GitLab subgroups (e.g. `group/subgroup/repo`).
pub fn parse_remote_host_and_path(remote_url: &str) -> Option<(String, String)> {
    let trimmed = remote_url.trim().trim_end_matches('/');
    if trimmed.is_empty() || trimmed.starts_with('/') || trimmed.starts_with('.') {
        return None;
    }

    let (host, raw_path) = if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
        .or_else(|| trimmed.strip_prefix("git://"))
    {
        let (authority, path) = rest.split_once('/')?;
        let host_port = authority.rsplit('@').next()?;
        let host = if host_port.starts_with('[') {
            host_port.split(']').next()?.trim_start_matches('[')
        } else {
            host_port.split(':').next()?
        };
        (host.trim().to_ascii_lowercase(), path)
    } else if let Some((left, path)) = trimmed.split_once(':') {
        if left.contains('/') {
            return None;
        }
        let host = left.rsplit('@').next()?.trim().to_ascii_lowercase();
        (host, path)
    } else {
        return None;
    };

    let clean_path = raw_path
        .trim_start_matches('/')
        .trim_end_matches('/')
        .strip_suffix(".git")
        .unwrap_or(raw_path.trim_start_matches('/').trim_end_matches('/'))
        .trim_end_matches('/');

    if host.is_empty() || !clean_path.contains('/') {
        return None;
    }
    Some((host, clean_path.to_string()))
}

/// Find the best local Git remote that points to the configured GitLab server.
/// Prefers `origin` when multiple remotes match.
pub fn detect_matching_remote(
    remotes: &[(String, String)],
    server_url: &str,
) -> Option<DetectedRemote> {
    let normalized = normalize_server_url(server_url).ok()?;
    let target_host = extract_host(&normalized)?;
    let mut fallback: Option<DetectedRemote> = None;

    for (name, url) in remotes {
        if let Some((host, project_path)) = parse_remote_host_and_path(url) {
            if host == target_host {
                let matched = DetectedRemote {
                    remote_name: name.clone(),
                    remote_url: url.clone(),
                    host,
                    project_path,
                };
                if name == "origin" {
                    return Some(matched);
                }
                if fallback.is_none() {
                    fallback = Some(matched);
                }
            }
        }
    }
    fallback
}

/// Percent-encode a GitLab `namespace/project` path for `/api/v4/projects/:id`.
pub fn percent_encode_project_path(path: &str) -> String {
    let mut out = String::with_capacity(path.len() * 2);
    for b in path.bytes() {
        let is_unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn keychain_account(server_url: &str) -> Result<String, String> {
    let normalized = normalize_server_url(server_url)?;
    extract_host(&normalized).ok_or_else(|| "Could not determine GitLab server host".into())
}

fn escape_security_arg(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' | '\r' => {}
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Save a read-only GitLab Personal Access Token to the macOS Keychain.
/// Uses `security -i` via stdin so the token is never exposed in process arguments.
#[cfg(target_os = "macos")]
pub fn save_token_keychain(server_url: &str, token: &str) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return delete_token_keychain(server_url);
    }
    let account = keychain_account(server_url)?;
    let cmd_line = format!(
        "add-generic-password -U -s {} -a {} -w {}\n",
        escape_security_arg(KEYCHAIN_SERVICE),
        escape_security_arg(&account),
        escape_security_arg(token),
    );
    let mut child = Command::new("/usr/bin/security")
        .arg("-i")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to access macOS Keychain: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(cmd_line.as_bytes())
            .map_err(|e| format!("Failed to write to macOS Keychain: {e}"))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| format!("Failed waiting for macOS Keychain: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Could not save GitLab token to macOS Keychain".into()
        } else {
            format!("Keychain error: {stderr}")
        });
    }
    Ok(())
}

#[cfg(not(target_os = "macos"))]
pub fn save_token_keychain(_server_url: &str, _token: &str) -> Result<(), String> {
    Err("Keychain storage is only supported on macOS".into())
}

/// Load a previously saved GitLab token from the macOS Keychain.
#[cfg(target_os = "macos")]
pub fn load_token_keychain(server_url: &str) -> Result<Option<String>, String> {
    let account = keychain_account(server_url)?;
    let output = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            &account,
            "-w",
        ])
        .output()
        .map_err(|e| format!("Failed to read macOS Keychain: {e}"))?;
    if output.status.success() {
        let token = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if token.is_empty() {
            Ok(None)
        } else {
            Ok(Some(token))
        }
    } else {
        // Exit code 44 means item not found in Keychain.
        let code = output.status.code().unwrap_or(-1);
        if code == 44 {
            Ok(None)
        } else {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if stderr.contains("could not be found") {
                Ok(None)
            } else {
                Err(if stderr.is_empty() {
                    "Could not read GitLab token from macOS Keychain".into()
                } else {
                    format!("Keychain error: {stderr}")
                })
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn load_token_keychain(_server_url: &str) -> Result<Option<String>, String> {
    Ok(None)
}

/// Delete a saved GitLab token from the macOS Keychain.
#[cfg(target_os = "macos")]
pub fn delete_token_keychain(server_url: &str) -> Result<(), String> {
    let account = keychain_account(server_url)?;
    let output = Command::new("/usr/bin/security")
        .args([
            "delete-generic-password",
            "-s",
            KEYCHAIN_SERVICE,
            "-a",
            &account,
        ])
        .output()
        .map_err(|e| format!("Failed to access macOS Keychain: {e}"))?;
    if output.status.success() {
        return Ok(());
    }
    let code = output.status.code().unwrap_or(-1);
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if code == 44 || stderr.contains("could not be found") {
        Ok(())
    } else {
        Err(if stderr.is_empty() {
            "Could not remove GitLab token from macOS Keychain".into()
        } else {
            format!("Keychain error: {stderr}")
        })
    }
}

#[cfg(not(target_os = "macos"))]
pub fn delete_token_keychain(_server_url: &str) -> Result<(), String> {
    Ok(())
}

/// Strictly read-only HTTP GET helper using `curl -K -` so the token never appears in `ps`.
fn gitlab_get_json(url: &str, token: &str) -> Result<String, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("No GitLab Personal Access Token configured".into());
    }
    let escaped_token = token.replace('\\', "\\\\").replace('"', "\\\"");
    let config_stdin = format!(
        "request = \"GET\"\nheader = \"PRIVATE-TOKEN: {escaped_token}\"\nheader = \"Accept: application/json\"\n"
    );

    let mut child = Command::new("curl")
        .args([
            "-sS",
            "--max-time",
            &DEFAULT_TIMEOUT_SECS.to_string(),
            "--write-out",
            "\n%{http_code}",
            "-K",
            "-",
            url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to run curl for GitLab request: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(config_stdin.as_bytes())
            .map_err(|e| format!("Failed to send headers to curl: {e}"))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("GitLab request failed: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            "Could not reach GitLab server".into()
        } else {
            format!("GitLab connection error: {stderr}")
        });
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    let (body, status_str) = match raw.rsplit_once('\n') {
        Some((b, code)) => (b, code.trim()),
        None => ("", raw.trim()),
    };
    let status: u16 = status_str.parse().unwrap_or(0);
    match status {
        200..=299 => Ok(body.to_string()),
        401 => Err("GitLab rejected the token (401 Unauthorized). Check that your Personal Access Token is valid and not expired.".into()),
        403 => Err("GitLab denied access (403 Forbidden). Make sure your token has the `read_api` scope.".into()),
        404 => Err("GitLab project or endpoint not found (404). Verify the server URL and project access.".into()),
        _ => {
            let snippet: String = body.trim().chars().take(160).collect();
            if snippet.is_empty() {
                Err(format!("GitLab returned HTTP {status}"))
            } else {
                Err(format!("GitLab returned HTTP {status}: {snippet}"))
            }
        }
    }
}

/// Parse `/api/v4/user` JSON response.
pub fn parse_user_json(body: &str) -> Result<GitLabUser, String> {
    serde_json::from_str::<GitLabUser>(body)
        .map_err(|e| format!("Unexpected GitLab user response: {e}"))
}

/// Parse `/api/v4/projects/:id` JSON response.
pub fn parse_project_json(body: &str) -> Result<GitLabProject, String> {
    serde_json::from_str::<GitLabProject>(body)
        .map_err(|e| format!("Unexpected GitLab project response: {e}"))
}

/// Verify credentials via read-only `GET /api/v4/user`.
pub fn fetch_current_user(server_url: &str, token: &str) -> Result<GitLabUser, String> {
    let base = normalize_server_url(server_url)?;
    let url = format!("{base}/api/v4/user");
    let body = gitlab_get_json(&url, token)?;
    parse_user_json(&body)
}

/// Fetch project metadata via read-only `GET /api/v4/projects/{encoded_path}`.
pub fn fetch_project(
    server_url: &str,
    token: &str,
    project_path: &str,
) -> Result<GitLabProject, String> {
    let base = normalize_server_url(server_url)?;
    let encoded = percent_encode_project_path(project_path);
    let url = format!("{base}/api/v4/projects/{encoded}");
    let body = gitlab_get_json(&url, token)?;
    parse_project_json(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_server_urls() {
        assert_eq!(normalize_server_url("").unwrap(), "https://gitlab.com");
        assert_eq!(
            normalize_server_url("gitlab.example.com/").unwrap(),
            "https://gitlab.example.com"
        );
        assert_eq!(
            normalize_server_url("https://gitlab.corp.internal:8443/").unwrap(),
            "https://gitlab.corp.internal:8443"
        );
        assert_eq!(
            normalize_server_url("http://localhost:8080/").unwrap(),
            "http://localhost:8080"
        );
        assert!(normalize_server_url("http://gitlab.example.com").is_err());
    }

    #[test]
    fn parses_ssh_https_and_subgroup_remotes() {
        assert_eq!(
            parse_remote_host_and_path("git@gitlab.com:team/app.git"),
            Some(("gitlab.com".into(), "team/app".into()))
        );
        assert_eq!(
            parse_remote_host_and_path("git@gitlab.example.com:org/sub/deep/repo.git"),
            Some(("gitlab.example.com".into(), "org/sub/deep/repo".into()))
        );
        assert_eq!(
            parse_remote_host_and_path("ssh://git@gitlab.example.com:2222/org/repo.git"),
            Some(("gitlab.example.com".into(), "org/repo".into()))
        );
        assert_eq!(
            parse_remote_host_and_path("https://oauth2@gitlab.com/org/sub/repo.git/"),
            Some(("gitlab.com".into(), "org/sub/repo".into()))
        );
        assert_eq!(parse_remote_host_and_path("/local/path/repo.git"), None);
    }

    #[test]
    fn detects_matching_remote_preferring_origin() {
        let remotes = vec![
            (
                "upstream".into(),
                "https://gitlab.com/other/project.git".into(),
            ),
            (
                "origin".into(),
                "git@gitlab.com:my-team/sub/project.git".into(),
            ),
            ("github".into(), "git@github.com:user/project.git".into()),
        ];
        let matched = detect_matching_remote(&remotes, "https://gitlab.com").unwrap();
        assert_eq!(matched.remote_name, "origin");
        assert_eq!(matched.project_path, "my-team/sub/project");

        assert!(detect_matching_remote(&remotes, "https://gitlab.selfhosted.io").is_none());
    }

    #[test]
    fn percent_encodes_nested_project_paths() {
        assert_eq!(
            percent_encode_project_path("group/sub group/my-repo"),
            "group%2Fsub%20group%2Fmy-repo"
        );
    }

    #[test]
    fn parses_gitlab_user_and_project_json() {
        let user = parse_user_json(
            r#"{"id":42,"username":"codaflux","name":"Codaflux Dev","web_url":"https://gitlab.com/codaflux"}"#,
        )
        .unwrap();
        assert_eq!(user.id, 42);
        assert_eq!(user.username, "codaflux");
        assert_eq!(user.name, "Codaflux Dev");

        let proj = parse_project_json(
            r#"{"id":99,"name":"sample-app","path_with_namespace":"team/sample-app","web_url":"https://gitlab.com/team/sample-app","default_branch":"main","visibility":"private","open_issues_count":5}"#,
        )
        .unwrap();
        assert_eq!(proj.id, 99);
        assert_eq!(proj.path_with_namespace, "team/sample-app");
        assert_eq!(proj.default_branch.as_deref(), Some("main"));
        assert_eq!(proj.open_issues_count, Some(5));
    }

    #[test]
    fn project_cache_hits_within_ttl() {
        let mut cache = GitLabProjectCache::default();
        let proj = GitLabProject {
            id: 1,
            name: "demo".into(),
            path_with_namespace: "org/demo".into(),
            web_url: "https://gitlab.com/org/demo".into(),
            default_branch: Some("main".into()),
            visibility: "private".into(),
            description: None,
            open_issues_count: Some(0),
        };
        cache.insert("https://gitlab.com", "org/demo", proj.clone());
        assert_eq!(
            cache.get("https://GITLAB.COM", "ORG/DEMO", Duration::from_secs(60)),
            Some(proj)
        );
        assert_eq!(
            cache.get("https://gitlab.com", "org/demo", Duration::ZERO),
            None
        );
    }
}
