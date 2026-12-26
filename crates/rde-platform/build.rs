use std::env;
use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=RDE_BUILD_COMMIT");
    println!("cargo:rerun-if-env-changed=RDE_UPDATE_REPO");

    let manifest = env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string());
    let git_dir = Path::new(&manifest).join("../../.git");
    let head = git_dir.join("HEAD");
    if head.exists() {
        println!("cargo:rerun-if-changed={}", head.display());
        // Commits movem a branch referenciada em HEAD, não o arquivo HEAD.
        if let Ok(head_text) = std::fs::read_to_string(&head)
            && let Some(reference) = head_text.trim().strip_prefix("ref: ")
        {
            let reference_path = git_dir.join(reference);
            if reference_path.exists() {
                println!("cargo:rerun-if-changed={}", reference_path.display());
            }
        }
    }
    let index = git_dir.join("index");
    if index.exists() {
        println!("cargo:rerun-if-changed={}", index.display());
    }

    let commit = env::var("RDE_BUILD_COMMIT")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .or_else(|| {
            Command::new("git")
                .args(["rev-parse", "--short=12", "HEAD"])
                .current_dir(&manifest)
                .output()
                .ok()
                .filter(|output| output.status.success())
                .and_then(|output| {
                    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    (!value.is_empty()).then_some(value)
                })
        })
        .unwrap_or_else(|| "unknown".to_string());

    println!("cargo:rustc-env=RDE_BUILD_COMMIT={commit}");
}
