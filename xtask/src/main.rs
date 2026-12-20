use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() {
    if let Err(err) = run() {
        eprintln!("xtask error: {err}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    match refs.as_slice() {
        [] | ["help" | "-h" | "--help"] => {
            eprintln!("Usage:\n  cargo run -p xtask -- bindgen [--check]");
            Ok(())
        }
        ["bindgen"] => refresh_bindings(false),
        ["bindgen", "--check"] => refresh_bindings(true),
        ["bindgen", "-h" | "--help"] => {
            eprintln!("Usage:\n  cargo run -p xtask -- bindgen [--check]");
            Ok(())
        }
        ["bindgen", "--check" | "-h" | "--help", extra, ..] => Err(format!(
            "unknown or unexpected bindgen argument: {extra}\nUsage:\n  cargo run -p xtask -- bindgen [--check]"
        )
        .into()),
        ["bindgen", other, ..] => Err(format!(
            "unknown or unexpected bindgen argument: {other}\nUsage:\n  cargo run -p xtask -- bindgen [--check]"
        )
        .into()),
        [other, ..] => Err(format!("unknown xtask command: {other}").into()),
    }
}

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives under the workspace root")
        .to_path_buf()
}

struct TemporaryBindings(PathBuf);

impl Drop for TemporaryBindings {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn refresh_bindings(check_only: bool) -> Result<()> {
    let root = repo_root();
    let sys_src = root.join("boxddd-sys/src");
    let modes = [
        (
            "default",
            "bindgen",
            sys_src.join("bindings_pregenerated.rs"),
        ),
        (
            "double",
            "bindgen,double-precision",
            sys_src.join("bindings_pregenerated_double.rs"),
        ),
    ];

    for (label, features, dest) in modes {
        let out_file = TemporaryBindings(env::temp_dir().join(format!(
            "boxddd-sys-bindgen-{label}-{}.rs",
            std::process::id()
        )));
        if out_file.0.exists() {
            fs::remove_file(&out_file.0)?;
        }

        let mut cmd = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cmd.current_dir(&root)
            .args([
                "check",
                "-p",
                "boxddd-sys",
                "--no-default-features",
                "--features",
                features,
            ])
            .env("BOXDDD_SYS_FORCE_BINDGEN", "1")
            .env("BOXDDD_SYS_SKIP_CC", "1")
            .env("BOXDDD_SYS_WRITE_BINDINGS", &out_file.0);

        let status = cmd.status()?;
        if !status.success() {
            return Err(format!("bindgen check failed for mode `{label}`").into());
        }

        let generated = fs::read_to_string(&out_file.0)?;

        if check_only {
            let existing = fs::read_to_string(&dest).unwrap_or_default();
            if existing.replace("\r\n", "\n") != generated.replace("\r\n", "\n") {
                return Err(format!(
                    "checked-in bindings at {} are out of date; run `cargo run -p xtask -- bindgen`",
                    dest.display()
                )
                .into());
            }
            eprintln!("ok: {} matches upstream headers", dest.display());
        } else {
            let normalized = generated.replace("\r\n", "\n");
            write_if_changed(&dest, normalized.as_bytes())?;
            eprintln!("updated: {}", dest.display());
        }
    }
    Ok(())
}

fn write_if_changed(path: &Path, content: &[u8]) -> Result<()> {
    if matches!(fs::read(path), Ok(existing) if existing == content) {
        return Ok(());
    }
    fs::write(path, content)?;
    Ok(())
}
