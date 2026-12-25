use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(target_os = "macos")]
pub const REVEAL_LABEL: &str = "Show in Finder";
#[cfg(target_os = "windows")]
pub const REVEAL_LABEL: &str = "Show in Explorer";
#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
pub const REVEAL_LABEL: &str = "Show in File Manager";

#[cfg(target_os = "macos")]
pub const MONO_FONT: &str = "Menlo";
#[cfg(target_os = "windows")]
pub const MONO_FONT: &str = "Consolas";
#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
pub const MONO_FONT: &str = "DejaVu Sans Mono";

pub fn has_macos_traffic_lights() -> bool {
    cfg!(target_os = "macos")
}

/// The time of day where the user is.
pub fn clock_time() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
    #[cfg(unix)]
    let (hour, minute, second) = {
        let now = now as libc::time_t;
        // SAFETY: `tm` is plain data, and both pointers are valid during the call.
        let time = unsafe {
            let mut time: libc::tm = std::mem::zeroed();
            libc::localtime_r(&now, &mut time);
            time
        };
        (time.tm_hour, time.tm_min, time.tm_sec)
    };
    #[cfg(not(unix))]
    let (hour, minute, second) = (now / 3600 % 24, now / 60 % 60, now % 60);
    format!("{hour:02}:{minute:02}:{second:02}")
}

pub fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(profile));
        }
        if let (Some(drive), Some(path)) = (std::env::var_os("HOMEDRIVE"), std::env::var_os("HOMEPATH")) {
            let mut combined = drive;
            combined.push(path);
            if !combined.is_empty() {
                return Some(PathBuf::from(combined));
            }
        }
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
}

pub fn expand_tilde(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        if let Some(home) = home_dir() {
            return home.join(rest).to_string_lossy().into_owned();
        }
    }
    raw.to_string()
}

#[cfg_attr(test, allow(dead_code))] // Tests use a temporary settings folder.
pub fn app_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        home_dir().map(|h| h.join("Library").join("Application Support").join("GitScylla"))
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join("AppData").join("Roaming")))
            .map(|dir| dir.join("GitScylla"))
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| home_dir().map(|h| h.join(".config")))
            .map(|dir| dir.join("GitScylla"))
    }
}

pub fn default_shell() -> String {
    #[cfg(target_os = "macos")]
    {
        std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "/bin/zsh".into())
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var("COMSPEC")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "powershell.exe".into())
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        std::env::var("SHELL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| {
                if Path::new("/bin/bash").exists() {
                    "/bin/bash".into()
                } else {
                    "/bin/sh".into()
                }
            })
    }
}

#[cfg(test)]
pub fn shell_command_flag(shell: &str) -> &'static str {
    let lower = Path::new(shell)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(shell)
        .to_ascii_lowercase();
    if lower == "cmd" || lower == "cmd.exe" {
        "/C"
    } else if lower.contains("powershell") || lower == "pwsh" || lower == "pwsh.exe" {
        "-Command"
    } else {
        "-c"
    }
}

pub fn ensure_gui_path() {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut parts: Vec<PathBuf> = std::env::split_paths(&current).collect();
    let mut extras: Vec<PathBuf> = Vec::new();

    #[cfg(target_os = "macos")]
    {
        for dir in [
            "/opt/homebrew/bin",
            "/opt/homebrew/sbin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ] {
            extras.push(PathBuf::from(dir));
        }
        if let Some(home) = home_dir() {
            extras.push(home.join(".cargo").join("bin"));
            extras.push(home.join(".local").join("bin"));
        }
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        for dir in ["/usr/local/bin", "/usr/bin", "/bin"] {
            extras.push(PathBuf::from(dir));
        }
        if let Some(home) = home_dir() {
            extras.push(home.join(".cargo").join("bin"));
            extras.push(home.join(".local").join("bin"));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(pf) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
            extras.push(pf.join("Git").join("cmd"));
            extras.push(pf.join("Git").join("usr").join("bin"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
            extras.push(local.join("Programs").join("Git").join("cmd"));
        }
        if let Some(home) = home_dir() {
            extras.push(home.join(".cargo").join("bin"));
        }
    }

    for extra in extras {
        if !parts.iter().any(|p| p == &extra) && extra.is_dir() {
            parts.push(extra);
        }
    }
    if let Ok(joined) = std::env::join_paths(parts) {
        std::env::set_var("PATH", joined);
    }
}

pub fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let res = Command::new("open").arg(url).spawn();
    #[cfg(target_os = "windows")]
    let res = Command::new("cmd").args(["/C", "start", "", url]).spawn();
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let res = Command::new("xdg-open").arg(url).spawn();
    res.map(|_| ()).map_err(|e| e.to_string())
}

pub fn open_path(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let res = Command::new("open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let res = Command::new("cmd")
        .args(["/C", "start", ""])
        .arg(path)
        .spawn();
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    let res = Command::new("xdg-open").arg(path).spawn();
    res.map(|_| ()).map_err(|e| e.to_string())
}

pub fn reveal_in_file_manager(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg("-R")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "windows")]
    {
        let arg = format!("/select,{}", path.display());
        Command::new("explorer")
            .arg(arg)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

pub fn open_in_editor(path: &Path, editor: &str) -> Result<(), String> {
    let ed = editor.trim();
    if ed.is_empty() || ed == "Default" {
        return open_path(path);
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-a", ed])
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let bin = match ed {
            "Visual Studio Code" | "VS Code" => "code",
            "Cursor" => "cursor",
            "Zed" => "zed",
            "Sublime Text" => "subl",
            "Neovim" => "nvim",
            "Vim" => "vim",
            other => other,
        };
        Command::new(bin)
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

pub fn open_in_terminal(dir: &Path, terminal: &str) -> Result<(), String> {
    let term = terminal.trim();
    #[cfg(target_os = "macos")]
    {
        let app_name = if term.is_empty() || term == "Default" {
            "Terminal"
        } else {
            term
        };
        Command::new("open")
            .args(["-a", app_name])
            .arg(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(target_os = "windows")]
    {
        if !term.is_empty() && term != "Default" && term != "Terminal" {
            return Command::new(term)
                .current_dir(dir)
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string());
        }
        if Command::new("wt").arg("-d").arg(dir).spawn().is_ok() {
            return Ok(());
        }
        Command::new("cmd")
            .args(["/C", "start", "", "cmd", "/K"])
            .current_dir(dir)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if !term.is_empty() && term != "Default" && term != "Terminal" {
            return Command::new(term)
                .current_dir(dir)
                .spawn()
                .map(|_| ())
                .map_err(|e| e.to_string());
        }
        for candidate in [
            "x-terminal-emulator",
            "gnome-terminal",
            "konsole",
            "alacritty",
            "kitty",
            "wezterm",
            "xterm",
        ] {
            if Command::new(candidate).current_dir(dir).spawn().is_ok() {
                return Ok(());
            }
        }
        Err("No supported terminal emulator found in PATH.".into())
    }
}

pub fn window_titlebar_options(title: &str) -> gpui::TitlebarOptions {
    #[cfg(target_os = "macos")]
    {
        gpui::TitlebarOptions {
            title: Some(title.to_string().into()),
            appears_transparent: true,
            traffic_light_position: Some(gpui::point(gpui::px(8.), gpui::px(14.))),
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        gpui::TitlebarOptions {
            title: Some(title.to_string().into()),
            appears_transparent: false,
            traffic_light_position: None,
        }
    }
}
