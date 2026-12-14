//! Offline verifier CLI for C01 capture attestation.
//!
//! Read-only: it opens a capture directory, verifies it, and prints a verdict.
//! Progress and diagnostics go to stderr; the verdict goes to stdout.
//!
//! Exit codes: 0 VERIFIED, 3 INCOMPLETE, 1 REJECTED, 2 usage error.

use std::path::PathBuf;
use std::process::ExitCode;

use retrocycles_arena_bridge::capture_attestation::codec::decode_hex;
use retrocycles_arena_bridge::capture_attestation::decoders::BuiltInDecoders;
use retrocycles_arena_bridge::capture_attestation::envelope::select_unprotector;
use retrocycles_arena_bridge::capture_attestation::verify::{VerifierConfig, verify_capture};

const HELP: &str = "\
c01-capture-verify -- verify a C01 capture against the Phase 1 attestation protocol

USAGE
  c01-capture-verify --capture <DIR> [OPTIONS]

OPTIONS
  --capture <DIR>                 capture root holding messages-v1.bin and
                                  launcher-evidence-v1.json or
                                  launcher-evidence-v2.json (required; v2 is
                                  preferred when both are present and its
                                  receipt is authenticated, never downgraded)
  --expect-executable-sha256 <HEX>
                                  reject the capture unless the executable hash
                                  is this 64-character lowercase hex value
  --expect-session-id <HEX>       reject the capture unless its session is this
                                  32-character lowercase hex value (replay guard)
  --allow-test-key-source         accept a test-only-plaintext key envelope.
                                  Not a trust anchor; for CI and frozen vectors
  --allow-legacy-key-envelope     accept dpapi-current-user, the unbound scheme
                                  written before session binding. Denied by
                                  default: a same-user process can mint one
  --json                          print one machine-readable JSON line instead
                                  of the human report
  -h, --help                      print this help and exit 0
  -V, --version                   print the version and exit 0

EXIT CODES
  0  VERIFIED    every check the protocol defines ran and passed
  3  INCOMPLETE  nothing failed, but something could not be checked here
                 (no key unprotector, no artifact to decode)
  1  REJECTED    at least one check failed (schema, session binding, counts)
  2  usage error

EXAMPLES
  c01-capture-verify --capture artifacts/c01-session1-profile-20261213-103901
  c01-capture-verify --capture . --json
  c01-capture-verify --capture . --expect-executable-sha256 <64 hex chars>

NOTES
  The verifier never writes, repairs, or deletes evidence. It reads the capture
  directory and the artifacts it inventories.

  On Windows the key source is the real DPAPI provider, and each envelope is
  opened with entropy bound to the authenticated session ID and its own purpose
  (session key or receipt key). Elsewhere no DPAPI provider is linked, so a
  capture in a portable build reports INCOMPLETE rather than VERIFIED.
";

fn main() -> ExitCode {
    match run(std::env::args().skip(1).collect()) {
        Ok(code) => code,
        Err(usage) => {
            eprintln!("error: {usage}");
            eprintln!("hint: run `c01-capture-verify --help` for usage");
            ExitCode::from(2)
        }
    }
}

struct Options {
    capture: PathBuf,
    expect_executable_sha256: Option<[u8; 32]>,
    expect_session_id: Option<[u8; 16]>,
    allow_test_key_source: bool,
    allow_legacy_key_envelope: bool,
    json: bool,
}

fn run(args: Vec<String>) -> Result<ExitCode, String> {
    let Some(options) = parse_args(&args)? else {
        return Ok(ExitCode::SUCCESS);
    };

    let key_unprotector = select_unprotector(
        options.allow_test_key_source,
        options.allow_legacy_key_envelope,
    );
    let counters = BuiltInDecoders;
    let config = VerifierConfig {
        key_unprotector,
        record_counters: &counters,
        expect_executable_sha256: options.expect_executable_sha256,
        expect_session_id: options.expect_session_id,
    };

    let report = verify_capture(&options.capture, &config);
    if options.json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.to_human());
    }
    if report.status != retrocycles_arena_bridge::capture_attestation::verify::Status::Verified {
        eprintln!(
            "verdict: {} ({} finding(s))",
            report.status.as_str(),
            report.findings.len()
        );
    }
    Ok(ExitCode::from(report.exit_code() as u8))
}

/// Returns `Ok(None)` when help or version was printed and the run should exit 0.
fn parse_args(args: &[String]) -> Result<Option<Options>, String> {
    let mut capture: Option<PathBuf> = None;
    let mut expect_executable_sha256 = None;
    let mut expect_session_id = None;
    let mut allow_test_key_source = false;
    let mut allow_legacy_key_envelope = false;
    let mut json = false;

    let mut index = 0;
    while index < args.len() {
        let arg = args[index].as_str();
        match arg {
            "-h" | "--help" => {
                print!("{HELP}");
                return Ok(None);
            }
            "-V" | "--version" => {
                println!("c01-capture-verify {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--json" => json = true,
            "--allow-test-key-source" => allow_test_key_source = true,
            "--allow-legacy-key-envelope" => allow_legacy_key_envelope = true,
            "--capture" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--capture needs a directory".to_string())?;
                capture = Some(PathBuf::from(value));
            }
            "--expect-executable-sha256" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--expect-executable-sha256 needs a hex value".to_string())?;
                let bytes = decode_hex(value, 32, "--expect-executable-sha256")
                    .map_err(|error| error.detail().to_string())?;
                let mut hash = [0u8; 32];
                hash.copy_from_slice(&bytes);
                expect_executable_sha256 = Some(hash);
            }
            "--expect-session-id" => {
                index += 1;
                let value = args
                    .get(index)
                    .ok_or_else(|| "--expect-session-id needs a hex value".to_string())?;
                let bytes = decode_hex(value, 16, "--expect-session-id")
                    .map_err(|error| error.detail().to_string())?;
                let mut session = [0u8; 16];
                session.copy_from_slice(&bytes);
                expect_session_id = Some(session);
            }
            other if other.starts_with('-') && other != "-" => {
                return Err(format!("unknown option {other}"));
            }
            other => {
                return Err(format!(
                    "unexpected argument {other}; the capture root is given with --capture"
                ));
            }
        }
        index += 1;
    }

    let capture = capture.ok_or_else(|| "--capture <DIR> is required".to_string())?;
    Ok(Some(Options {
        capture,
        expect_executable_sha256,
        expect_session_id,
        allow_test_key_source,
        allow_legacy_key_envelope,
        json,
    }))
}
