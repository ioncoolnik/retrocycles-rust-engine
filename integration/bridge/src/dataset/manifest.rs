//! Dataset manifest and integrity (Stage 7).
//! Generates the approved dataset manifest.
use crate::dataset::record::DATASET_SCHEMA_VERSION;
use crate::dataset::splitter::{SplitConfig, SplitResult};
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::Path;

/// Dataset manifest.
#[derive(Clone, Debug)]
pub struct DatasetManifest {
    /// DS4V frame envelope version, independent of the sample schema.
    pub frame_format_version: u32,
    /// Dataset sample layout identifier (not the source TRANSL01 schema).
    pub sample_schema_version: u32,
    pub format_version: u32,
    pub generation_version: u32,
    pub schema_version: u32,
    pub source_directory: String,
    pub output_directory: String,
    pub timestamp: String,
    pub split_config: SplitConfig,
    pub is_leaky: bool,
    pub source_sessions: Vec<String>,
    pub eligible_count: u64,
    pub rejected_count: u64,
    pub total_source_records: u64,
    pub rejection_reasons: Vec<(String, u64)>,
    pub total_samples: u64,
    pub train_count: u64,
    pub validation_count: u64,
    pub test_count: u64,
    pub total_chunks: u64,
    pub total_bytes: u64,
    pub manifest_digest: [u8; 32],
    pub chunk_integrity: Vec<ChunkIntegrity>,
}

/// Integrity information for a single chunk.
#[derive(Clone, Debug)]
pub struct ChunkIntegrity {
    pub file_name: String,
    pub record_count: u64,
    pub first_tick: u64,
    pub last_tick: u64,
    pub sha256: [u8; 32],
}

pub fn generate_manifest(
    split_result: &SplitResult,
    source_directory: &str,
    output_directory: &str,
    chunk_integrity: Vec<ChunkIntegrity>,
    writer_stats: Option<&crate::dataset::writer::DatasetWriterStats>,
) -> DatasetManifest {
    let total_samples: u64 = split_result
        .session_memberships
        .iter()
        .map(|m| m.sample_count)
        .sum();
    let source_sessions: Vec<String> = split_result
        .session_memberships
        .iter()
        .map(|m| m.session_id.clone())
        .collect();
    let (total_chunks, total_bytes) = match writer_stats {
        Some(ws) => (ws.total_chunks, ws.total_bytes),
        None => (split_result.session_memberships.len() as u64, 0),
    };
    let manifest = DatasetManifest {
        frame_format_version: 2,
        sample_schema_version: 2,
        format_version: 2,
        generation_version: 2,
        schema_version: DATASET_SCHEMA_VERSION,
        source_directory: source_directory.to_string(),
        output_directory: output_directory.to_string(),
        timestamp: chrono_timestamp(),
        split_config: split_result.config.clone(),
        is_leaky: split_result.is_leaky,
        source_sessions,
        // This format has no independent causal proof or origin attestation.
        eligible_count: 0,
        rejected_count: 0,
        total_source_records: total_samples,
        rejection_reasons: Vec::new(),
        total_samples,
        train_count: split_result.train_samples.len() as u64,
        validation_count: split_result.validation_samples.len() as u64,
        test_count: split_result.test_samples.len() as u64,
        total_chunks,
        total_bytes,
        manifest_digest: [0u8; 32],
        chunk_integrity,
    };
    manifest
}

pub fn compute_chunk_sha256(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    let result = hasher.finalize();
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&result);
    digest
}

pub fn compute_manifest_digest(manifest: &DatasetManifest) -> [u8; 32] {
    // Canonical serialized field order; creation time remains useful metadata but is
    // excluded from identity so equivalent dataset contents have the same digest.
    let mut canonical = manifest.clone();
    canonical.timestamp.clear();
    canonical.manifest_digest = [0; 32];
    let result = Sha256::digest(serialize_manifest(&canonical).as_bytes());
    let mut digest = [0u8; 32];
    digest.copy_from_slice(&result);
    digest
}

pub fn validate_chunk_integrity(manifest: &DatasetManifest, directory: &Path) -> io::Result<bool> {
    for ci in &manifest.chunk_integrity {
        let path = directory.join(&ci.file_name);
        let data =
            fs::read(&path).map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        let actual_digest = compute_chunk_sha256(&data);
        if actual_digest != ci.sha256 {
            return Ok(false);
        }
    }
    Ok(true)
}

fn chrono_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format!("{}.{}", now.as_secs(), now.subsec_millis())
}

/// Serializes the manifest to text format.
pub fn serialize_manifest(manifest: &DatasetManifest) -> String {
    let mut out = String::new();
    out.push_str("frame_format_version=");
    out.push_str(&manifest.frame_format_version.to_string());
    out.push('\n');

    out.push_str("sample_schema_version=");
    out.push_str(&manifest.sample_schema_version.to_string());
    out.push('\n');

    out.push_str("format_version=");
    out.push_str(&manifest.format_version.to_string());
    out.push_str("\n");

    out.push_str("generation_version=");
    out.push_str(&manifest.generation_version.to_string());
    out.push_str("\n");

    out.push_str("schema_version=");
    out.push_str(&manifest.schema_version.to_string());
    out.push_str("\n");

    out.push_str("source_directory=");
    out.push_str(&manifest.source_directory);
    out.push_str("\n");

    out.push_str("output_directory=");
    out.push_str(&manifest.output_directory);
    out.push_str("\n");

    out.push_str("timestamp=");
    out.push_str(&manifest.timestamp);
    out.push_str("\n");

    out.push_str("is_leaky=");
    out.push_str(&manifest.is_leaky.to_string());
    out.push_str("\n");

    out.push_str("split_min_sessions=");
    out.push_str(&manifest.split_config.min_sessions.to_string());
    out.push_str("\n");
    out.push_str("split_train_ratio_bits=");
    out.push_str(&manifest.split_config.train_ratio.to_bits().to_string());
    out.push_str("\n");
    out.push_str("split_validation_ratio_bits=");
    out.push_str(&manifest.split_config.validation_ratio.to_bits().to_string());
    out.push_str("\n");
    out.push_str("split_test_ratio_bits=");
    out.push_str(&manifest.split_config.test_ratio.to_bits().to_string());
    out.push_str("\n");
    out.push_str("split_allow_leaky=");
    out.push_str(&manifest.split_config.allow_leaky_split.to_string());
    out.push_str("\n");
    out.push_str("split_seed=");
    out.push_str(&manifest.split_config.seed.to_string());
    out.push_str("\n");

    out.push_str("eligible_count=");
    out.push_str(&manifest.eligible_count.to_string());
    out.push_str("\n");

    out.push_str("rejected_count=");
    out.push_str(&manifest.rejected_count.to_string());
    out.push_str("\n");

    out.push_str("total_source_records=");
    out.push_str(&manifest.total_source_records.to_string());
    out.push_str("\n");

    out.push_str("total_samples=");
    out.push_str(&manifest.total_samples.to_string());
    out.push_str("\n");

    out.push_str("train_count=");
    out.push_str(&manifest.train_count.to_string());
    out.push_str("\n");

    out.push_str("validation_count=");
    out.push_str(&manifest.validation_count.to_string());
    out.push_str("\n");

    out.push_str("test_count=");
    out.push_str(&manifest.test_count.to_string());
    out.push_str("\n");

    out.push_str("total_chunks=");
    out.push_str(&manifest.total_chunks.to_string());
    out.push_str("\n");

    out.push_str("total_bytes=");
    out.push_str(&manifest.total_bytes.to_string());
    out.push_str("\n");

    out.push_str("manifest_digest=");
    out.push_str(
        &manifest
            .manifest_digest
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect::<String>(),
    );
    out.push_str("\n");

    out.push_str("source_sessions=");
    out.push_str(&manifest.source_sessions.join(","));
    out.push_str("\n");

    out.push_str("rejection_reasons=");
    for (reason, count) in &manifest.rejection_reasons {
        out.push_str(&format!("{}:{},", reason, count));
    }
    out.push_str("\n");

    out.push_str("chunk_integrity_count=");
    out.push_str(&manifest.chunk_integrity.len().to_string());
    out.push_str("\n");

    for ci in &manifest.chunk_integrity {
        out.push_str(&format!(
            "chunk:{}:{}:{}:{}:{}\n",
            ci.file_name,
            ci.record_count,
            ci.first_tick,
            ci.last_tick,
            ci.sha256
                .iter()
                .map(|b| format!("{:02x}", b))
                .collect::<String>()
        ));
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::splitter::SessionMembership;
    use crate::dataset::splitter::{SplitAssignment, SplitConfig, SplitResult};
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn generate_manifest_basic() {
        let config = SplitConfig::default();
        let result = SplitResult {
            train_samples: vec![],
            validation_samples: vec![],
            test_samples: vec![],
            session_memberships: vec![SessionMembership {
                session_id: "0102030405060708090a0b0c0d0e0f10".to_string(),
                session_hex: [1u8; 16],
                sample_count: 5,
                split: SplitAssignment::Train,
            }],
            config,
            is_leaky: false,
        };
        let chunk_integrity = vec![ChunkIntegrity {
            file_name: "chunk-0000.ds4v".to_string(),
            record_count: 5,
            first_tick: 100,
            last_tick: 200,
            sha256: [1u8; 32],
        }];
        let manifest = generate_manifest(&result, "/source", "/output", chunk_integrity, None);
        assert_eq!(manifest.format_version, 2);
        assert_eq!(manifest.schema_version, DATASET_SCHEMA_VERSION);
        assert_eq!(manifest.total_samples, 5);
        assert_eq!(manifest.train_count, 0);
        assert_eq!(manifest.validation_count, 0);
        assert_eq!(manifest.test_count, 0);
        assert_eq!(manifest.total_chunks, 1);
        assert!(!manifest.is_leaky);
    }

    #[test]
    fn manifest_digest_is_deterministic() {
        let config = SplitConfig::default();
        let result = SplitResult {
            train_samples: vec![],
            validation_samples: vec![],
            test_samples: vec![],
            session_memberships: vec![],
            config,
            is_leaky: false,
        };
        let manifest1 = generate_manifest(&result, "/source", "/output", vec![], None);
        let manifest2 = generate_manifest(&result, "/source", "/output", vec![], None);
        assert_eq!(
            compute_manifest_digest(&manifest1),
            compute_manifest_digest(&manifest2)
        );
    }

    #[test]
    fn serialize_manifest_contains_required_fields() {
        let config = SplitConfig::default();
        let result = SplitResult {
            train_samples: vec![],
            validation_samples: vec![],
            test_samples: vec![],
            session_memberships: vec![],
            config,
            is_leaky: false,
        };
        let manifest = generate_manifest(&result, "/source", "/output", vec![], None);
        let serialized = serialize_manifest(&manifest);
        assert!(serialized.contains("format_version="));
        assert!(serialized.contains("schema_version="));
        assert!(serialized.contains("frame_format_version=2\n"));
        assert!(serialized.contains("sample_schema_version=2\n"));
        assert!(serialized.contains("is_leaky=false"));
        assert!(serialized.contains("total_samples="));
        assert!(serialized.contains("train_count="));
        assert!(serialized.contains("validation_count="));
        assert!(serialized.contains("test_count="));
        assert!(serialized.contains("total_chunks="));
    }

    #[test]
    fn compute_chunk_sha256_is_deterministic() {
        let data = b"test data for hashing";
        assert_eq!(compute_chunk_sha256(data), compute_chunk_sha256(data));
        assert!(!compute_chunk_sha256(data).iter().all(|&b| b == 0));
    }

    #[test]
    fn validate_chunk_integrity_passes() {
        let dir = TempDir::new().unwrap();
        let data = b"test chunk data";
        fs::write(dir.path().join("chunk-0000.ds4v"), data).unwrap();
        let digest = compute_chunk_sha256(data);
        let manifest = DatasetManifest {
            frame_format_version: 2,
            sample_schema_version: 2,
            format_version: 2,
            generation_version: 1,
            schema_version: DATASET_SCHEMA_VERSION,
            source_directory: "/source".to_string(),
            output_directory: dir.path().to_str().unwrap().to_string(),
            timestamp: "2026-12-08".to_string(),
            split_config: SplitConfig::default(),
            is_leaky: false,
            source_sessions: vec![],
            eligible_count: 0,
            rejected_count: 0,
            total_source_records: 5,
            rejection_reasons: Vec::new(),
            total_samples: 0,
            train_count: 0,
            validation_count: 0,
            test_count: 0,
            total_chunks: 1,
            total_bytes: data.len() as u64,
            manifest_digest: [0u8; 32],
            chunk_integrity: vec![ChunkIntegrity {
                file_name: "chunk-0000.ds4v".to_string(),
                record_count: 1,
                first_tick: 100,
                last_tick: 200,
                sha256: digest,
            }],
        };
        assert!(validate_chunk_integrity(&manifest, dir.path()).unwrap());
    }

    #[test]
    fn validate_chunk_integrity_fails_on_modified_chunk() {
        let dir = TempDir::new().unwrap();
        let data = b"original data";
        fs::write(dir.path().join("chunk-0000.ds4v"), data).unwrap();
        let original_digest = compute_chunk_sha256(data);
        fs::write(dir.path().join("chunk-0000.ds4v"), b"modified data").unwrap();
        let manifest = DatasetManifest {
            frame_format_version: 2,
            sample_schema_version: 2,
            format_version: 2,
            generation_version: 1,
            schema_version: DATASET_SCHEMA_VERSION,
            source_directory: "/source".to_string(),
            output_directory: dir.path().to_str().unwrap().to_string(),
            timestamp: "2026-12-08".to_string(),
            split_config: SplitConfig::default(),
            is_leaky: false,
            source_sessions: vec![],
            eligible_count: 0,
            rejected_count: 0,
            total_source_records: 0,
            rejection_reasons: Vec::new(),
            total_samples: 0,
            train_count: 0,
            validation_count: 0,
            test_count: 0,
            total_chunks: 1,
            total_bytes: data.len() as u64,
            manifest_digest: [0u8; 32],
            chunk_integrity: vec![ChunkIntegrity {
                file_name: "chunk-0000.ds4v".to_string(),
                record_count: 1,
                first_tick: 100,
                last_tick: 200,
                sha256: original_digest,
            }],
        };
        assert!(!validate_chunk_integrity(&manifest, dir.path()).unwrap());
    }
}
