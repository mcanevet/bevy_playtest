//! Cwd/HOME check child for the battery regression tests
//! (tests/it/battery.rs). It verifies the worktree-default contract:
//! under `cargo test`, the child runs in the package directory
//! (`CARGO_MANIFEST_DIR`), gets fresh HOME and XDG directories, and can
//! still read `./Cargo.toml`.
//!
//! Deliberately NOT an App run (same rationale as
//! `takeover_demo_noop`): the test observes WHERE the child writes,
//! not what it runs — the takeover/report path is irrelevant.
//!
//! Exit codes:
//! - exit 0: all checks passed.
//! - exit 2: cwd is not the caller's package directory.
//! - exit 3: HOME is missing, shared with cwd, or not fresh.
//! - exit 4: cwd-relative reads were broken.
//! - exit 5: XDG save directories were missing, shared, non-empty, or unwritable.
fn main() {
    let cwd = std::env::current_dir().expect("child cwd");
    let repo_dir = std::env::var_os("CARGO_MANIFEST_DIR")
        .expect("CARGO_MANIFEST_DIR is inherited from cargo test");
    let cwd_real = std::fs::canonicalize(&cwd).expect("canonicalize child cwd");
    let repo_real = std::fs::canonicalize(&*repo_dir).expect("canonicalize CARGO_MANIFEST_DIR");
    if cwd_real != repo_real {
        eprintln!(
            "cwd_check FAILED: child cwd ({cwd:?}) is not the package dir ({repo_dir:?}); \
             the battery must inherit the caller's working directory"
        );
        std::process::exit(2);
    }
    let home = std::env::var_os("HOME").expect("the battery sets HOME on every child");
    let home_real = std::fs::canonicalize(&home).expect("canonicalize child HOME");
    if home_real == cwd_real || home_real == repo_real || !home_real.is_dir() {
        eprintln!("cwd_check FAILED: HOME ({home:?}) is not a distinct fresh directory");
        std::process::exit(3);
    }
    let home_count = std::fs::read_dir(&home_real)
        .expect("read child HOME")
        .count();
    if home_count != 0 {
        eprintln!(
            "cwd_check FAILED: HOME ({home:?}) was not fresh (contains {home_count} entries)"
        );
        std::process::exit(3);
    }
    std::fs::write(home_real.join("home_marker.txt"), b"home").expect("write HOME-resolved marker");
    // Read-preservation half of the contract: the child runs in the
    // caller's worktree, so `./Cargo.toml` must remain readable.
    if !std::path::Path::new("./Cargo.toml").exists() {
        eprintln!("cwd_check FAILED: ./Cargo.toml is not readable from the child cwd");
        std::process::exit(4);
    }
    for key in [
        "XDG_DATA_HOME",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
        "XDG_STATE_HOME",
    ] {
        let Some(val) = std::env::var_os(key) else {
            eprintln!("cwd_check FAILED: {key} not set by battery isolation");
            std::process::exit(5);
        };
        let path = std::path::PathBuf::from(val);
        let real = std::fs::canonicalize(&path).expect("canonicalize XDG save dir");
        if real == cwd_real || real == repo_real || real == home_real || !real.is_dir() {
            eprintln!("cwd_check FAILED: {key} is not a distinct fresh directory: {path:?}");
            std::process::exit(5);
        }
        let count = std::fs::read_dir(&real).expect("read XDG save dir").count();
        if count != 0 {
            eprintln!("cwd_check FAILED: {key} was not fresh (contains {count} entries)");
            std::process::exit(5);
        }
        std::fs::write(real.join("xdg_marker.txt"), b"xdg").expect("write XDG marker");
    }
}
