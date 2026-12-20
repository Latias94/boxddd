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

#[derive(Debug, PartialEq, Eq)]
enum CommandAction {
    Help,
    Bindgen { check_only: bool },
}

fn parse_args(args: &[&str]) -> std::result::Result<CommandAction, String> {
    match args {
        [] | ["help" | "-h" | "--help"] => Ok(CommandAction::Help),
        ["help" | "-h" | "--help", extra, ..] => Err(format!(
            "unknown or unexpected help argument: {extra}\nUsage:\n  cargo run -p xtask -- bindgen [--check]"
        )),
        ["bindgen"] => Ok(CommandAction::Bindgen { check_only: false }),
        ["bindgen", "--check"] => Ok(CommandAction::Bindgen { check_only: true }),
        ["bindgen", "-h" | "--help"] => Ok(CommandAction::Help),
        ["bindgen", "--check" | "-h" | "--help", extra, ..] => Err(format!(
            "unknown or unexpected bindgen argument: {extra}\nUsage:\n  cargo run -p xtask -- bindgen [--check]"
        )),
        ["bindgen", other, ..] => Err(format!(
            "unknown or unexpected bindgen argument: {other}\nUsage:\n  cargo run -p xtask -- bindgen [--check]"
        )),
        [other, ..] => Err(format!("unknown xtask command: {other}")),
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    match parse_args(&refs).map_err(|msg| -> Box<dyn Error> { msg.into() })? {
        CommandAction::Help => {
            eprintln!("Usage:\n  cargo run -p xtask -- bindgen [--check]");
            Ok(())
        }
        CommandAction::Bindgen { check_only } => refresh_bindings(check_only),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_args_handles_valid_and_unexpected_options() {
        assert_eq!(parse_args(&[]), Ok(CommandAction::Help));
        assert_eq!(parse_args(&["help"]), Ok(CommandAction::Help));
        assert_eq!(parse_args(&["-h"]), Ok(CommandAction::Help));
        assert_eq!(parse_args(&["--help"]), Ok(CommandAction::Help));
        assert_eq!(
            parse_args(&["bindgen"]),
            Ok(CommandAction::Bindgen { check_only: false })
        );
        assert_eq!(
            parse_args(&["bindgen", "--check"]),
            Ok(CommandAction::Bindgen { check_only: true })
        );
        assert_eq!(parse_args(&["bindgen", "--help"]), Ok(CommandAction::Help));

        for (argv, expected_first_line) in [
            (
                &["help", "--unexpected-r8"][..],
                "unknown or unexpected help argument: --unexpected-r8",
            ),
            (
                &["--help", "--extra-r8"][..],
                "unknown or unexpected help argument: --extra-r8",
            ),
            (
                &["-h", "--extra-r8"][..],
                "unknown or unexpected help argument: --extra-r8",
            ),
            (
                &["bindgen", "--check", "--typo-r8"][..],
                "unknown or unexpected bindgen argument: --typo-r8",
            ),
            (
                &["bindgen", "--help", "--extra-r8"][..],
                "unknown or unexpected bindgen argument: --extra-r8",
            ),
            (
                &["bindgen", "--chek-r8"][..],
                "unknown or unexpected bindgen argument: --chek-r8",
            ),
            (
                &["unknown-cmd-r8"][..],
                "unknown xtask command: unknown-cmd-r8",
            ),
        ] {
            let err = parse_args(argv).unwrap_err();
            assert_eq!(
                err.lines().next(),
                Some(expected_first_line),
                "unexpected error {err:?} for {argv:?}"
            );
        }
    }
}
