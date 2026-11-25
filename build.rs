use std::fs;
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed=Cargo.toml");

    let manifest_dir = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string()),
    );
    let target_dir = manifest_dir.join("target");
    let _ = fs::create_dir_all(&target_dir);
    let counter_path = target_dir.join(".build_number");

    let next: u64 = fs::read_to_string(&counter_path)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
        .saturating_add(1);

    let _ = fs::write(&counter_path, format!("{next}\n"));
    println!("cargo:rustc-env=GITSCYLLA_BUILD_NUMBER={next}");
}
