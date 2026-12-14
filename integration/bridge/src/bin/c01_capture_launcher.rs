//! Command-line entry point of the Windows capture launcher.
//!
//! Usage:
//!
//! ```text
//! c01-capture-launcher --image <exe> --capture-root <dir>
//!                      [--expected-image-sha256 <hex64>]
//!                      [--message-timeout-seconds <n>]
//!                      [--exit-timeout-seconds <n>]
//!                      [-- <child argument>...]
//! ```
//!
//! Exit codes: `0` capture completed and the v2 receipt written, `1` the capture
//! failed (the message log and partial artifacts stay on disk), `2` usage error,
//! `3` this is not a Windows build.

use std::process::ExitCode;

#[cfg(windows)]
fn main() -> ExitCode {
    windows_main()
}

#[cfg(not(windows))]
fn main() -> ExitCode {
    eprintln!("c01-capture-launcher: this launcher is Windows-only; run it on the recording host.");
    ExitCode::from(3)
}

#[cfg(windows)]
fn windows_main() -> ExitCode {
    use std::path::PathBuf;
    use std::time::Duration;

    use retrocycles_arena_bridge::capture_attestation::launcher::windows::{LauncherOptions, run};

    let mut image: Option<PathBuf> = None;
    let mut capture_root: Option<PathBuf> = None;
    let mut expected: Option<[u8; 32]> = None;
    let mut message_timeout = Duration::from_secs(60);
    let mut exit_timeout = Duration::from_secs(300);
    let mut child_args: Vec<String> = Vec::new();

    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--image" => match args.next() {
                Some(value) => image = Some(PathBuf::from(value)),
                None => return usage("--image needs a path"),
            },
            "--capture-root" => match args.next() {
                Some(value) => capture_root = Some(PathBuf::from(value)),
                None => return usage("--capture-root needs a path"),
            },
            "--expected-image-sha256" => match args.next() {
                Some(value) => match decode_hash(&value) {
                    Some(hash) => expected = Some(hash),
                    None => return usage("--expected-image-sha256 needs 64 lowercase hex digits"),
                },
                None => return usage("--expected-image-sha256 needs a value"),
            },
            "--message-timeout-seconds" => match args.next().and_then(|v| v.parse().ok()) {
                Some(seconds) => message_timeout = Duration::from_secs(seconds),
                None => return usage("--message-timeout-seconds needs a number"),
            },
            "--exit-timeout-seconds" => match args.next().and_then(|v| v.parse().ok()) {
                Some(seconds) => exit_timeout = Duration::from_secs(seconds),
                None => return usage("--exit-timeout-seconds needs a number"),
            },
            "--" => {
                child_args.extend(args.by_ref());
                break;
            }
            other => return usage(&format!("unknown argument \"{other}\"")),
        }
    }

    let (Some(image), Some(capture_root)) = (image, capture_root) else {
        return usage("--image and --capture-root are required");
    };
    let options = LauncherOptions {
        image,
        capture_root,
        child_args,
        message_timeout,
        exit_timeout,
        expected_image_sha256: expected,
    };
    match run(&options) {
        Ok(outcome) => {
            println!(
                "{} {} pid={} exit={}",
                outcome.evidence_path.display(),
                encode_hash(&outcome.evidence_sha256),
                outcome.pid,
                outcome.exit_code
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}: {}", error.code().as_str(), error.detail());
            ExitCode::from(1)
        }
    }
}

#[cfg(windows)]
fn usage(problem: &str) -> ExitCode {
    eprintln!("c01-capture-launcher: {problem}");
    eprintln!(
        "usage: c01-capture-launcher --image <exe> --capture-root <dir> \
         [--expected-image-sha256 <hex64>] [--message-timeout-seconds <n>] \
         [--exit-timeout-seconds <n>] [-- <child argument>...]"
    );
    ExitCode::from(2)
}

#[cfg(windows)]
fn decode_hash(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (index, pair) in text.as_bytes().chunks(2).enumerate() {
        let high = hex(pair[0])?;
        let low = hex(pair[1])?;
        out[index] = (high << 4) | low;
    }
    Some(out)
}

#[cfg(windows)]
fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(windows)]
fn encode_hash(hash: &[u8; 32]) -> String {
    let mut text = String::with_capacity(64);
    for byte in hash {
        text.push_str(&format!("{byte:02x}"));
    }
    text
}
