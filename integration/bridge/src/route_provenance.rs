//! Bounded, versioned capture provenance. This is diagnostic metadata, not attestation.
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) const FILE_NAME: &str = "capture-provenance-v1.txt";
const MAX_BYTES: usize = 16 * 1024;
const MAX_EXECUTABLE_BYTES: u64 = 512 * 1024 * 1024;
const SIDECAR_LIMIT: u64 = 16 * 1024;
static SESSION_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub session_id: String,
    pub sidecar_sha256: Option<String>,
    pub rows_sha256: String,
    pub record_count: u64,
    pub first_key: Option<crate::route_input::RouteEvidenceKey>,
    pub last_key: Option<crate::route_input::RouteEvidenceKey>,
}

#[derive(Clone, Debug)]
pub struct CaptureStart {
    pub session_id: String,
    pub start_utc_us: Option<u64>,
    pub executable_name: String,
    pub executable_sha256: Option<String>,
    pub pe_machine: String,
    pub rust_target_arch: String,
    pub build_id: String,
    pub diagnostics: String,
    pub shadow: String,
    pub benchmark_mode: String,
    pub route_shadow: String,
    pub territory_shadow: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Validation {
    Valid,
    Missing,
    Invalid(String),
    Unverified(String),
}

pub(crate) fn utc_epoch_us() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|duration| u64::try_from(duration.as_micros()).ok())
}

impl CaptureStart {
    pub(crate) fn now() -> Self {
        let start_utc_us = utc_epoch_us();
        let pid = std::process::id();
        let serial = SESSION_COUNTER.fetch_add(1, Ordering::Relaxed);
        // Unique session label only; it is deliberately not described as a nonce or signature.
        let seed = format!("{pid}:{}:{serial}", start_utc_us.unwrap_or(0));
        let session_id = hex(&Sha256::digest(seed.as_bytes())[..16]);
        let executable = std::env::current_exe().ok();
        let executable_name = executable
            .as_deref()
            .and_then(Path::file_name)
            .map(|name| percent_encode(name.to_string_lossy().as_bytes()))
            .unwrap_or_else(|| "unknown".into());
        let (executable_sha256, pe_machine) = executable
            .as_deref()
            .map(|path| {
                (
                    hash_file(path).ok(),
                    executable_machine(path).unwrap_or("unknown".into()),
                )
            })
            .unwrap_or((None, "unknown".into()));
        Self {
            session_id,
            start_utc_us,
            executable_name,
            executable_sha256,
            pe_machine,
            rust_target_arch: std::env::consts::ARCH.into(),
            build_id: option_env!("RETROCYCLES_BUILD_ID")
                .unwrap_or("unknown")
                .into(),
            diagnostics: normalized_env("RETROCYCLES_ARENA_DIAGNOSTICS"),
            shadow: normalized_env("RETROCYCLES_ARENA_SHADOW"),
            benchmark_mode: normalized_env("RETROCYCLES_ARENA_BENCH_MODE"),
            route_shadow: normalized_env("RETROCYCLES_ARENA_ROUTE_SHADOW"),
            territory_shadow: normalized_env("RETROCYCLES_ARENA_ROUTE_TERRITORY"),
        }
    }

    pub(crate) fn session_id(&self) -> &str {
        &self.session_id
    }
}

fn normalized_env(name: &str) -> String {
    match std::env::var(name) {
        Ok(value)
            if value.len() <= 64
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)) =>
        {
            value
        }
        Ok(_) => "invalid".into(),
        Err(std::env::VarError::NotPresent) => "unset".into(),
        Err(_) => "unavailable".into(),
    }
}

fn percent_encode(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len().min(256) * 3);
    for byte in bytes.iter().take(256) {
        if byte.is_ascii_alphanumeric() || b"._-".contains(byte) {
            result.push(char::from(*byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(result, "%{byte:02X}");
        }
    }
    result
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut result = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(result, "{byte:02x}");
    }
    result
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_EXECUTABLE_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "executable exceeds provenance size limit",
        ));
    }
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    let mut total = 0_u64;
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        total = total.checked_add(count as u64).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "executable size overflow")
        })?;
        if total > MAX_EXECUTABLE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "executable grew beyond provenance size limit",
            ));
        }
        hasher.update(&buffer[..count]);
    }
    Ok(hex(&hasher.finalize()))
}

/// Reads the machine architecture from an executable's header. Supports PE
/// images (Windows) and ELF images (Linux); other formats are an error so the
/// capture stays explicitly unverified instead of silently trusted.
fn executable_machine(path: &Path) -> io::Result<String> {
    use std::io::{Seek, SeekFrom};
    let mut file = File::open(path)?;
    let mut header = [0_u8; 64];
    file.read_exact(&mut header)?;
    if &header[..4] == b"\x7fELF" {
        let machine = u16::from_le_bytes(header[18..20].try_into().expect("fixed header slice"));
        return Ok(match machine {
            0x0003 => "i386",
            0x0028 => "arm",
            0x003e => "amd64",
            0x00b7 => "arm64",
            _ => "unknown",
        }
        .into());
    }
    if &header[..2] != b"MZ" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing DOS header",
        ));
    }
    let pe_offset =
        u32::from_le_bytes(header[60..64].try_into().expect("fixed header slice")) as u64;
    if pe_offset > 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "PE header offset exceeds limit",
        ));
    }
    file.seek(SeekFrom::Start(pe_offset))?;
    let mut pe = [0_u8; 6];
    file.read_exact(&mut pe)?;
    if &pe[..4] != b"PE\0\0" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "missing PE signature",
        ));
    }
    Ok(match u16::from_le_bytes([pe[4], pe[5]]) {
        0x014c => "i386",
        0x8664 => "amd64",
        0xaa64 => "arm64",
        0x01c0 | 0x01c4 => "arm",
        _ => "unknown",
    }
    .into())
}

fn key_fields(prefix: &str, key: crate::route_input::RouteEvidenceKey) -> String {
    format!(
        "{prefix}_abi_version={}\n{prefix}_generation={}\n{prefix}_round={}\n{prefix}_tick={}\n{prefix}_simulation_bits={:016x}\n",
        key.abi_version,
        key.generation,
        key.round_number,
        key.capture_tick,
        key.simulation_time_bits
    )
}

fn architecture_pair_matches(rust_target_arch: &str, pe_machine: &str) -> bool {
    matches!(
        (rust_target_arch, pe_machine),
        ("x86", "i386") | ("x86_64", "amd64") | ("aarch64", "arm64") | ("arm", "arm")
    )
}

/// Pure, deterministic sidecar serialization. Given identical inputs it must
/// produce identical bytes so the manifest's sidecar SHA-256 is reproducible.
#[allow(clippy::too_many_arguments)]
fn render_sidecar(
    start: &CaptureStart,
    end_utc_us: Option<u64>,
    end_hash: Option<&str>,
    hash_status: &str,
    rows_sha256: &str,
    record_count: u64,
    first: Option<crate::route_input::RouteEvidenceKey>,
    last: Option<crate::route_input::RouteEvidenceKey>,
) -> String {
    use crate::route_reconcile::SHUTDOWN_REPORT_NAME;
    let mut text = format!(
        "# schema=1\nmetadata_source=measured_by_recorder_process\ntrust=recorded_metadata_not_attestation\nsession_id={}\nprocess_id={}\nprocess_start_time=unknown\nexecutable_name={}\nexecutable_sha256={}\nexecutable_sha256_end={}\nexecutable_hash_status={}\npe_machine={}\nrust_target_arch={}\nbridge_version={}\nbuild_id={}\ncpp_toolchain=unknown\nrecorder_format=ARNROU01\nrecorder_schema=1\nmanifest_schema=1\nshutdown_schema=1\ncapture_start_utc_us={}\ncapture_end_utc_us={}\nshutdown_status=finalizing_before_manifest_and_receipt\nconfig_route_record=1\nconfig_diagnostics={}\nconfig_shadow={}\nconfig_route_shadow={}\nconfig_territory_shadow={}\nconfig_benchmark_mode={}\nrecord_count={}\nsequence_rows_sha256={}\n",
        start.session_id,
        std::process::id(),
        start.executable_name,
        start.executable_sha256.as_deref().unwrap_or("unknown"),
        end_hash.unwrap_or("unknown"),
        hash_status,
        start.pe_machine,
        start.rust_target_arch,
        env!("CARGO_PKG_VERSION"),
        percent_encode(start.build_id.as_bytes()),
        start
            .start_utc_us
            .map_or_else(|| "unknown".into(), |value| value.to_string()),
        end_utc_us.map_or_else(|| "unknown".into(), |value| value.to_string()),
        start.diagnostics,
        start.shadow,
        start.route_shadow,
        start.territory_shadow,
        start.benchmark_mode,
        record_count,
        rows_sha256,
    );
    if let Some(key) = first {
        text.push_str(&key_fields("first", key));
    } else {
        text.push_str("first_key=unknown\n");
    }
    if let Some(key) = last {
        text.push_str(&key_fields("last", key));
    } else {
        text.push_str("last_key=unknown\n");
    }
    text.push_str(&format!("shutdown_receipt={SHUTDOWN_REPORT_NAME}\n"));
    text
}

pub(crate) fn write_sidecar(
    directory: &Path,
    start: &CaptureStart,
    rows_sha256: &str,
    record_count: u64,
    first: Option<crate::route_input::RouteEvidenceKey>,
    last: Option<crate::route_input::RouteEvidenceKey>,
) -> io::Result<(Binding, bool)> {
    let end_utc_us = utc_epoch_us();
    let end_hash = std::env::current_exe()
        .ok()
        .and_then(|path| hash_file(&path).ok());
    let hash_status = match (&start.executable_sha256, &end_hash) {
        (Some(start_hash), Some(end)) if start_hash == end => "measured_unchanged",
        (Some(_), Some(_)) => "changed_during_capture",
        _ => "unavailable",
    };
    let text = render_sidecar(
        start,
        end_utc_us,
        end_hash.as_deref(),
        hash_status,
        rows_sha256,
        record_count,
        first,
        last,
    );
    if text.len() > MAX_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "provenance sidecar exceeds bound",
        ));
    }
    let sidecar_hash = sha256(text.as_bytes());
    let partial = directory.join(format!("{FILE_NAME}.partial"));
    let final_path = directory.join(FILE_NAME);
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&partial)?;
    output.write_all(text.as_bytes())?;
    output.sync_all()?;
    drop(output);
    let readback = fs::read(&partial)?;
    if readback != text.as_bytes() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "provenance readback mismatch",
        ));
    }
    if final_path.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "provenance sidecar already exists",
        ));
    }
    fs::rename(partial, final_path)?;
    let usable = hash_status == "measured_unchanged"
        && architecture_pair_matches(&start.rust_target_arch, &start.pe_machine)
        && start.start_utc_us.is_some()
        && end_utc_us.is_some();
    Ok((
        Binding {
            session_id: start.session_id.clone(),
            sidecar_sha256: Some(sidecar_hash),
            rows_sha256: rows_sha256.into(),
            record_count,
            first_key: first,
            last_key: last,
        },
        usable,
    ))
}

pub(crate) fn validate_file(directory: &Path, expected: &Binding) -> Validation {
    let path = directory.join(FILE_NAME);
    let metadata = match fs::metadata(&path) {
        Ok(value) => value,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Validation::Missing,
        Err(error) => return Validation::Invalid(error.to_string()),
    };
    if !metadata.is_file() || metadata.len() > SIDECAR_LIMIT {
        return Validation::Invalid("sidecar type or size invalid".into());
    }
    let bytes = match File::open(path).and_then(|file| {
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(SIDECAR_LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > SIDECAR_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "sidecar exceeds read limit",
            ));
        }
        Ok(bytes)
    }) {
        Ok(bytes) => bytes,
        Err(error) => return Validation::Invalid(error.to_string()),
    };
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(_) => return Validation::Invalid("sidecar is not UTF-8".into()),
    };
    if text.lines().next() != Some("# schema=1") {
        return Validation::Invalid("unsupported provenance schema".into());
    }
    let mut fields = std::collections::BTreeMap::new();
    for line in text.lines().skip(1) {
        let Some((key, value)) = line.split_once('=') else {
            return Validation::Invalid("malformed provenance field".into());
        };
        if fields.insert(key, value).is_some() {
            return Validation::Invalid(format!("duplicate provenance field {key}"));
        }
    }
    let required = [
        "metadata_source",
        "trust",
        "session_id",
        "process_id",
        "process_start_time",
        "executable_name",
        "executable_sha256",
        "executable_sha256_end",
        "executable_hash_status",
        "pe_machine",
        "rust_target_arch",
        "bridge_version",
        "build_id",
        "cpp_toolchain",
        "recorder_format",
        "recorder_schema",
        "manifest_schema",
        "shutdown_schema",
        "capture_start_utc_us",
        "capture_end_utc_us",
        "shutdown_status",
        "config_route_record",
        "config_diagnostics",
        "config_shadow",
        "config_route_shadow",
        "config_territory_shadow",
        "config_benchmark_mode",
        "record_count",
        "sequence_rows_sha256",
        "shutdown_receipt",
    ];
    if let Some(missing) = required.iter().find(|key| !fields.contains_key(**key)) {
        return Validation::Invalid(format!("missing field {missing}"));
    }
    let session = fields.get("session_id").copied().unwrap_or_default();
    let rows_digest = fields
        .get("sequence_rows_sha256")
        .copied()
        .unwrap_or_default();
    if session.len() != 32
        || !session.bytes().all(|byte| byte.is_ascii_hexdigit())
        || rows_digest.len() != 64
        || !rows_digest.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Validation::Invalid("invalid session or sequence digest encoding".into());
    }
    if fields.get("session_id").copied() != Some(expected.session_id.as_str()) {
        return Validation::Invalid("session mismatch".into());
    }
    if expected.sidecar_sha256.as_deref() != Some(sha256(&bytes).as_str()) {
        return Validation::Invalid("sidecar SHA-256 mismatch".into());
    }
    if fields.get("sequence_rows_sha256").copied() != Some(expected.rows_sha256.as_str()) {
        return Validation::Invalid("manifest row digest mismatch".into());
    }
    if fields
        .get("record_count")
        .and_then(|value| value.parse::<u64>().ok())
        != Some(expected.record_count)
    {
        return Validation::Invalid("record count mismatch".into());
    }
    let key_parts = |prefix: &str| -> Option<()> {
        if fields
            .get(format!("{prefix}_abi_version").as_str())?
            .parse::<u32>()
            .ok()?
            != crate::observation::ARENA_OBSERVATION_ABI_VERSION
        {
            return None;
        }
        fields
            .get(format!("{prefix}_generation").as_str())?
            .parse::<u64>()
            .ok()?;
        fields
            .get(format!("{prefix}_round").as_str())?
            .parse::<u32>()
            .ok()?;
        fields
            .get(format!("{prefix}_tick").as_str())?
            .parse::<u64>()
            .ok()?;
        let bits = fields.get(format!("{prefix}_simulation_bits").as_str())?;
        (bits.len() == 16 && bits.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(())
    };
    if expected.record_count > 0 && (key_parts("first").is_none() || key_parts("last").is_none()) {
        return Validation::Invalid("missing or malformed sequence endpoint keys".into());
    }
    for (prefix, key) in [("first", expected.first_key), ("last", expected.last_key)] {
        match key {
            Some(key)
                if key_parts(prefix).is_some()
                    && fields.get(format!("{prefix}_generation").as_str()).copied()
                        == Some(key.generation.to_string().as_str())
                    && fields.get(format!("{prefix}_round").as_str()).copied()
                        == Some(key.round_number.to_string().as_str())
                    && fields.get(format!("{prefix}_tick").as_str()).copied()
                        == Some(key.capture_tick.to_string().as_str())
                    && fields
                        .get(format!("{prefix}_simulation_bits").as_str())
                        .copied()
                        == Some(format!("{:016x}", key.simulation_time_bits).as_str()) => {}
            None if expected.record_count == 0
                && fields.get(format!("{prefix}_key").as_str()).copied() == Some("unknown") => {}
            _ => return Validation::Invalid(format!("{prefix} observation key mismatch")),
        }
    }
    let hash = fields
        .get("executable_sha256")
        .copied()
        .unwrap_or("unknown");
    let end_hash = fields
        .get("executable_sha256_end")
        .copied()
        .unwrap_or("unknown");
    if hash == "unknown"
        || end_hash == "unknown"
        || hash.len() != 64
        || !hash.bytes().all(|byte| byte.is_ascii_hexdigit())
        || !end_hash.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Validation::Unverified("executable SHA-256 is unavailable or invalid".into());
    }
    if end_hash != hash || fields.get("executable_hash_status") != Some(&"measured_unchanged") {
        return Validation::Invalid("executable hash changed during capture".into());
    }
    if fields.get("trust") != Some(&"recorded_metadata_not_attestation") {
        return Validation::Invalid("invalid trust boundary marker".into());
    }
    if fields.get("recorder_format") != Some(&"ARNROU01")
        || fields.get("recorder_schema") != Some(&"1")
        || fields.get("manifest_schema") != Some(&"1")
        || fields.get("shutdown_schema") != Some(&"1")
    {
        return Validation::Invalid("unsupported recorder format/schema".into());
    }
    if fields.get("metadata_source") != Some(&"measured_by_recorder_process")
        || fields.get("shutdown_status") != Some(&"finalizing_before_manifest_and_receipt")
        || fields.get("shutdown_receipt") != Some(&crate::route_reconcile::SHUTDOWN_REPORT_NAME)
    {
        return Validation::Invalid("invalid provenance stage markers".into());
    }
    let start = fields
        .get("capture_start_utc_us")
        .and_then(|v| v.parse::<u64>().ok());
    let end = fields
        .get("capture_end_utc_us")
        .and_then(|v| v.parse::<u64>().ok());
    if start.is_none() || end.is_none_or(|end| start.is_some_and(|start| end < start)) {
        return Validation::Invalid("invalid capture timestamps".into());
    }
    let pe_machine = fields.get("pe_machine").copied().unwrap_or("unknown");
    let rust_arch = fields.get("rust_target_arch").copied().unwrap_or("");
    if pe_machine == "unknown" || rust_arch.is_empty() || rust_arch == "unknown" {
        return Validation::Unverified("executable or target architecture unavailable".into());
    }
    if !architecture_pair_matches(rust_arch, pe_machine) {
        return Validation::Invalid("executable architecture mismatch".into());
    }
    Validation::Valid
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};

    static TEMP_DIR_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    fn temp_dir() -> std::path::PathBuf {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        loop {
            let sequence = TEMP_DIR_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "route-provenance-{}-{timestamp}-{sequence}",
                std::process::id()
            ));
            match fs::create_dir(&path) {
                Ok(()) => return path,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("cannot create route provenance test directory: {error}"),
            }
        }
    }

    fn fixture(directory: &Path) -> Binding {
        let start = CaptureStart::now();
        write_sidecar(directory, &start, &sha256(b"rows"), 0, None, None)
            .unwrap()
            .0
    }

    #[test]
    fn test_temp_directories_are_unique_within_a_process() {
        let first = temp_dir();
        let second = temp_dir();
        assert_ne!(first, second);
        assert!(first.is_dir());
        assert!(second.is_dir());
        fs::remove_dir_all(first).unwrap();
        fs::remove_dir_all(second).unwrap();
    }

    #[test]
    fn sha256_known_vector() {
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
    #[test]
    fn session_ids_are_fixed_size_and_different() {
        let a = CaptureStart::now();
        let b = CaptureStart::now();
        assert_eq!(a.session_id.len(), 32);
        assert_ne!(a.session_id, b.session_id);
    }

    #[test]
    fn provenance_sidecar_validates_and_binds_manifest_rows_and_session() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        assert_eq!(validate_file(&dir, &binding), Validation::Valid);
        let mut wrong_session = binding.clone();
        wrong_session.session_id.push('0');
        assert!(matches!(
            validate_file(&dir, &wrong_session),
            Validation::Invalid(_)
        ));
        let mut wrong_rows = binding.clone();
        wrong_rows.rows_sha256 = sha256(b"other rows");
        assert!(matches!(
            validate_file(&dir, &wrong_rows),
            Validation::Invalid(_)
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_unsupported_and_malformed_provenance_are_distinct() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        fs::remove_file(dir.join(FILE_NAME)).unwrap();
        assert_eq!(validate_file(&dir, &binding), Validation::Missing);
        fs::write(dir.join(FILE_NAME), "# schema=99\n").unwrap();
        assert!(
            matches!(validate_file(&dir, &binding), Validation::Invalid(reason) if reason.contains("unsupported"))
        );
        let malformed = "# schema=1\nsession_id=x\nsession_id=y\n";
        fs::write(dir.join(FILE_NAME), malformed).unwrap();
        let mut binding = binding;
        binding.sidecar_sha256 = Some(sha256(malformed.as_bytes()));
        assert!(
            matches!(validate_file(&dir, &binding), Validation::Invalid(reason) if reason.contains("duplicate"))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn executable_hash_mismatch_is_not_accepted_as_provenance() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let path = dir.join(FILE_NAME);
        let text = fs::read_to_string(&path).unwrap();
        let mut changed = text.clone();
        let original = changed
            .lines()
            .find(|line| line.starts_with("executable_sha256_end="))
            .unwrap()
            .to_owned();
        changed = changed.replace(
            &original,
            &format!("executable_sha256_end={}", "0".repeat(64)),
        );
        fs::write(&path, &changed).unwrap();
        let mut binding = binding;
        binding.sidecar_sha256 = Some(sha256(changed.as_bytes()));
        assert!(
            matches!(validate_file(&dir, &binding), Validation::Invalid(reason) if reason.contains("changed"))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unavailable_executable_identity_remains_explicitly_unverified() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let path = dir.join(FILE_NAME);
        let mut text = fs::read_to_string(&path).unwrap();
        let original = text
            .lines()
            .find(|line| line.starts_with("executable_sha256="))
            .unwrap()
            .to_owned();
        text = text.replace(&original, "executable_sha256=unknown");
        let original_end = text
            .lines()
            .find(|line| line.starts_with("executable_sha256_end="))
            .unwrap()
            .to_owned();
        text = text.replace(&original_end, "executable_sha256_end=unknown");
        text = text.replace(
            "executable_hash_status=measured_unchanged",
            "executable_hash_status=unavailable",
        );
        fs::write(&path, &text).unwrap();
        let mut binding = binding;
        binding.sidecar_sha256 = Some(sha256(text.as_bytes()));
        assert!(
            matches!(validate_file(&dir, &binding), Validation::Unverified(reason) if reason.contains("unavailable"))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sidecar_hash_and_required_fields_are_checked() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let path = dir.join(FILE_NAME);
        let text = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            text.replace("bridge_version=", "bridge_version_missing="),
        )
        .unwrap();
        let validation = validate_file(&dir, &binding);
        assert!(
            matches!(validation, Validation::Invalid(reason) if reason.contains("missing field"))
        );
        let changed = fs::read_to_string(&path).unwrap();
        let mut updated = binding;
        updated.sidecar_sha256 = Some(sha256(changed.as_bytes()));
        assert!(
            matches!(validate_file(&dir, &updated), Validation::Invalid(reason) if reason.contains("missing field"))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn sidecar_digest_mismatch_is_rejected() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let path = dir.join(FILE_NAME);
        let text = fs::read_to_string(&path).unwrap();
        fs::write(
            &path,
            text.replace("config_route_record=1", "config_route_record=0"),
        )
        .unwrap();
        assert_eq!(
            validate_file(&dir, &binding),
            Validation::Invalid("sidecar SHA-256 mismatch".into())
        );
        fs::remove_dir_all(dir).unwrap();
    }

    fn key(tick: u64) -> crate::route_input::RouteEvidenceKey {
        crate::route_input::RouteEvidenceKey {
            abi_version: crate::observation::ARENA_OBSERVATION_ABI_VERSION,
            generation: 3,
            round_number: 2,
            capture_tick: tick,
            simulation_time_bits: (tick as f64 * 0.5).to_bits(),
        }
    }

    fn set_field(text: &mut String, field: &str, value: &str) {
        let prefix = format!("{field}=");
        let mut found = false;
        let mut rebuilt = String::with_capacity(text.len());
        for line in text.lines() {
            if line.strip_prefix(&prefix).is_some() {
                found = true;
                rebuilt.push_str(&prefix);
                rebuilt.push_str(value);
            } else {
                rebuilt.push_str(line);
            }
            rebuilt.push('\n');
        }
        assert!(found, "field {field} is not present");
        *text = rebuilt;
    }

    /// Rewrite the sidecar and update the expected sidecar digest, so tests can
    /// isolate one semantic defect instead of tripping the outer SHA check.
    fn rewrite(directory: &Path, binding: &Binding, mutate: impl FnOnce(&mut String)) -> Binding {
        let path = directory.join(FILE_NAME);
        let mut text = fs::read_to_string(&path).unwrap();
        mutate(&mut text);
        fs::write(&path, text.as_bytes()).unwrap();
        Binding {
            sidecar_sha256: Some(sha256(text.as_bytes())),
            ..binding.clone()
        }
    }

    fn assert_rejected(directory: &Path, binding: &Binding, needle: &str) {
        match validate_file(directory, binding) {
            Validation::Invalid(reason) => {
                assert!(
                    reason.contains(needle),
                    "unexpected invalid reason: {reason}"
                );
            }
            other => panic!("expected Invalid containing {needle:?}, got {other:?}"),
        }
    }

    #[test]
    fn sidecar_serialization_is_deterministic() {
        let start = CaptureStart::now();
        let (first, last) = (key(7), key(9));
        let render = || {
            render_sidecar(
                &start,
                Some(123),
                Some("ab"),
                "measured_unchanged",
                &sha256(b"rows"),
                2,
                Some(first),
                Some(last),
            )
        };
        let a = render();
        let b = render();
        assert_eq!(a, b);
        assert!(a.starts_with("# schema=1\nmetadata_source=measured_by_recorder_process\n"));
        assert!(a.ends_with("shutdown_receipt=recorder-shutdown-v1.csv\n"));
        assert_eq!(
            a.lines()
                .filter(|line| line.starts_with("session_id="))
                .count(),
            1
        );
        let fields: Vec<_> = a
            .lines()
            .map(|line| line.split_once('=').map(|(name, _)| name))
            .collect();
        let repeated: Vec<_> = b
            .lines()
            .map(|line| line.split_once('=').map(|(name, _)| name))
            .collect();
        assert_eq!(fields, repeated);
        assert_eq!(*fields.last().unwrap(), Some("shutdown_receipt"));
    }

    #[test]
    fn architecture_pair_mismatch_is_invalid_not_accepted() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let text = fs::read_to_string(dir.join(FILE_NAME)).unwrap();
        let rust_arch = text
            .lines()
            .find_map(|line| line.strip_prefix("rust_target_arch="))
            .expect("target architecture field");
        let wrong_pe = if rust_arch == "x86" { "amd64" } else { "i386" };
        let binding = rewrite(&dir, &binding, |text| {
            set_field(text, "pe_machine", wrong_pe)
        });
        assert_rejected(&dir, &binding, "architecture mismatch");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unknown_architecture_remains_unverified() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| {
            set_field(text, "pe_machine", "unknown")
        });
        assert!(matches!(
            validate_file(&dir, &binding),
            Validation::Unverified(reason) if reason.contains("architecture")
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn truncated_sidecar_is_invalid() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| {
            let half = text.len() / 2;
            text.truncate(half);
        });
        match validate_file(&dir, &binding) {
            Validation::Invalid(_) => {}
            other => panic!("truncated sidecar must be invalid, got {other:?}"),
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn oversized_sidecar_is_invalid() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let path = dir.join(FILE_NAME);
        fs::write(&path, vec![b'a'; (SIDECAR_LIMIT + 1) as usize]).unwrap();
        let mut binding = binding;
        binding.sidecar_sha256 = Some(sha256(&fs::read(&path).unwrap()));
        assert_rejected(&dir, &binding, "size");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn malformed_and_duplicate_fields_are_invalid() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| text.push_str("missing-equals\n"));
        assert!(matches!(
            validate_file(&dir, &binding),
            Validation::Invalid(reason) if reason.contains("malformed")
        ));
        fs::remove_dir_all(dir).unwrap();

        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| {
            let session = text
                .lines()
                .find_map(|line| line.strip_prefix("session_id="))
                .expect("session field")
                .to_owned();
            text.push_str(&format!("session_id={session}\n"));
        });
        assert!(matches!(
            validate_file(&dir, &binding),
            Validation::Invalid(reason) if reason.contains("duplicate")
        ));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn record_count_and_stage_markers_are_checked() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| set_field(text, "record_count", "9"));
        assert_rejected(&dir, &binding, "record count");
        fs::remove_dir_all(dir).unwrap();

        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| {
            set_field(text, "manifest_schema", "2")
        });
        assert_rejected(&dir, &binding, "format/schema");
        fs::remove_dir_all(dir).unwrap();

        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| {
            set_field(text, "metadata_source", "guessed");
        });
        assert_rejected(&dir, &binding, "stage markers");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn session_and_sequence_digest_mismatches_are_invalid() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| {
            set_field(text, "session_id", &"0".repeat(32));
        });
        assert_rejected(&dir, &binding, "session mismatch");
        fs::remove_dir_all(dir).unwrap();

        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| {
            set_field(text, "sequence_rows_sha256", &"1".repeat(64));
        });
        assert_rejected(&dir, &binding, "manifest row digest mismatch");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn executable_hash_change_during_capture_is_invalid() {
        let dir = temp_dir();
        let binding = fixture(&dir);
        let binding = rewrite(&dir, &binding, |text| {
            set_field(text, "executable_sha256_end", &"0".repeat(64));
        });
        assert_rejected(&dir, &binding, "changed during capture");
        fs::remove_dir_all(dir).unwrap();
    }
}
