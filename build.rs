use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=../.git/HEAD");

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);

    // Compact 6-char hex digest of the build timestamp (changes on every rebuild)
    let stamp = ((nanos >> 20) ^ (nanos & 0xffff_ffff)) as u64;
    let short_stamp = format!("{:06x}", stamp & 0x00ff_ffff);

    let git_short = Command::new("git")
        .args(["rev-parse", "--short=6", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let build_id = match git_short {
        Some(sha) => format!("{sha}-{short_stamp}"),
        None => short_stamp,
    };

    println!("cargo:rustc-env=GITSCYLLA_BUILD_ID={build_id}");
}
