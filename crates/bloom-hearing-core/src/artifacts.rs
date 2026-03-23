use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use bloom_hearing_contract::ENVELOPE_SCHEMA_VERSION;
use bloom_hearing_contract::ResolutionTier;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;
use walkdir::WalkDir;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ArtifactMeta {
    pub schema_version: String,
    pub run_id: String,
    pub timestamp_unix: i64,
    pub input_fingerprint: String,
    pub resolution_tier: String,
    pub asr_model: String,
}

impl ArtifactMeta {
    pub fn new(
        run_id: String,
        timestamp_unix: i64,
        input_fingerprint: String,
        resolution_tier: String,
        asr_model: String,
    ) -> Self {
        Self {
            schema_version: ENVELOPE_SCHEMA_VERSION.to_string(),
            run_id,
            timestamp_unix,
            input_fingerprint,
            resolution_tier,
            asr_model,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtractionSegment {
    pub index: i64,
    pub start_sec: f64,
    pub end_sec: f64,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ExtractionArtifact {
    pub meta: ArtifactMeta,
    pub input_path: String,
    pub duration_sec: f64,
    pub cache_key: String,
    pub segments: Vec<ExtractionSegment>,
    pub voice_context: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ReviewArtifact {
    pub meta: ArtifactMeta,
    pub source_extraction_json: String,
    pub cleaned_markdown: String,
    pub segment_count: i64,
    pub cleanup_failures: i64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RunMetadataArtifact {
    pub command: String,
    pub run_id: String,
    pub timestamp_unix: i64,
    pub input_fingerprint: String,
    pub resolution_tier: String,
    pub asr_model: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PipelineArtifact {
    pub meta: ArtifactMeta,
    pub command: String,
    pub result: Value,
    pub artifacts: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ArtifactKind {
    Extraction,
    Review,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScannedArtifact {
    pub path: PathBuf,
    pub kind: ArtifactKind,
    pub input_fingerprint: Option<String>,
    pub resolution_tier: Option<ResolutionTier>,
    pub resolution_tier_raw: Option<String>,
    pub run_id: Option<String>,
    pub timestamp_unix: Option<i64>,
    pub usable: bool,
}

pub fn load_extraction_artifact(path: &Path) -> Result<ExtractionArtifact> {
    let contents = fs::read_to_string(path)
        .with_context(|| format!("failed to read extraction artifact: {}", path.display()))?;
    serde_json::from_str(&contents)
        .with_context(|| format!("failed to parse extraction artifact: {}", path.display()))
}

pub fn load_review_artifact(path: &Path) -> Result<ReviewArtifact> {
    let contents = fs::read_to_string(path)
        .with_context(|| format!("failed to read review artifact: {}", path.display()))?;
    serde_json::from_str(&contents)
        .with_context(|| format!("failed to parse review artifact: {}", path.display()))
}

pub fn scan_extraction_artifacts(cache_dir: &Path) -> Result<Vec<ScannedArtifact>> {
    scan_artifacts(cache_dir, ArtifactKind::Extraction, "extraction.json")
}

pub fn scan_review_artifacts(runs_dir: &Path) -> Result<Vec<ScannedArtifact>> {
    scan_artifacts(runs_dir, ArtifactKind::Review, "review.json")
}

pub fn candidate_cmp(left: &ScannedArtifact, right: &ScannedArtifact) -> Ordering {
    let left_timestamp = left.timestamp_unix.unwrap_or_default();
    let right_timestamp = right.timestamp_unix.unwrap_or_default();
    right_timestamp.cmp(&left_timestamp).then_with(|| {
        left.run_id
            .as_deref()
            .unwrap_or_default()
            .cmp(right.run_id.as_deref().unwrap_or_default())
    })
}

pub fn extraction_text(artifact: &ExtractionArtifact) -> String {
    artifact
        .segments
        .iter()
        .map(|segment| segment.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

fn scan_artifacts(
    base_dir: &Path,
    kind: ArtifactKind,
    file_name: &str,
) -> Result<Vec<ScannedArtifact>> {
    if !base_dir.exists() {
        return Ok(Vec::new());
    }
    let mut scanned = Vec::new();
    for entry in WalkDir::new(base_dir)
        .into_iter()
        .filter_map(|entry| entry.ok())
    {
        if !entry.file_type().is_file() {
            continue;
        }
        if entry.file_name() != file_name {
            continue;
        }
        scanned.push(scan_single_artifact(entry.path(), kind)?);
    }
    Ok(scanned)
}

fn scan_single_artifact(path: &Path, kind: ArtifactKind) -> Result<ScannedArtifact> {
    let contents = fs::read_to_string(path)
        .with_context(|| format!("failed to read artifact candidate: {}", path.display()))?;
    let value = match serde_json::from_str::<Value>(&contents) {
        Ok(value) => value,
        Err(_) => {
            return Ok(ScannedArtifact {
                path: path.to_path_buf(),
                kind,
                input_fingerprint: None,
                resolution_tier: None,
                resolution_tier_raw: None,
                run_id: None,
                timestamp_unix: None,
                usable: false,
            });
        }
    };
    let meta = value.get("meta");
    let input_fingerprint = meta
        .and_then(|meta| meta.get("input_fingerprint"))
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let resolution_tier_raw = meta
        .and_then(|meta| meta.get("resolution_tier"))
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let resolution_tier = resolution_tier_raw
        .as_deref()
        .and_then(|value| value.parse::<ResolutionTier>().ok());
    let run_id = meta
        .and_then(|meta| meta.get("run_id"))
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let timestamp_unix = meta
        .and_then(|meta| meta.get("timestamp_unix"))
        .and_then(Value::as_i64);
    let usable = match kind {
        ArtifactKind::Extraction => {
            let asr_model = meta
                .and_then(|meta| meta.get("asr_model"))
                .and_then(Value::as_str)
                .is_some();
            let segments = value.get("segments").and_then(Value::as_array);
            let segments_usable = segments
                .map(|segments| segments.iter().all(is_usable_segment))
                .unwrap_or(false);
            input_fingerprint.is_some()
                && resolution_tier.is_some()
                && run_id.is_some()
                && timestamp_unix.is_some()
                && asr_model
                && segments_usable
        }
        ArtifactKind::Review => {
            let cleaned_markdown = value
                .get("cleaned_markdown")
                .and_then(Value::as_str)
                .is_some();
            input_fingerprint.is_some()
                && resolution_tier.is_some()
                && run_id.is_some()
                && timestamp_unix.is_some()
                && cleaned_markdown
        }
    };
    Ok(ScannedArtifact {
        path: path.to_path_buf(),
        kind,
        input_fingerprint,
        resolution_tier,
        resolution_tier_raw,
        run_id,
        timestamp_unix,
        usable,
    })
}

fn is_usable_segment(value: &Value) -> bool {
    value.get("text").and_then(Value::as_str).is_some()
        && value.get("index").and_then(Value::as_i64).is_some()
        && value.get("start_sec").and_then(Value::as_f64).is_some()
        && value.get("end_sec").and_then(Value::as_f64).is_some()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::ArtifactKind;
    use super::ArtifactMeta;
    use super::ExtractionArtifact;
    use super::ExtractionSegment;
    use super::ReviewArtifact;
    use super::scan_extraction_artifacts;
    use super::scan_review_artifacts;

    #[test]
    fn scan_ignores_malformed_and_detects_usable_artifacts() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let cache_dir = temp_dir.path().join("cache").join("key");
        fs::create_dir_all(&cache_dir).expect("cache dir");
        fs::write(cache_dir.join("broken-extraction.json"), "not json").expect("write broken file");
        fs::write(
            cache_dir.join("extraction.json"),
            serde_json::to_string_pretty(&ExtractionArtifact {
                meta: ArtifactMeta::new(
                    "run-a".to_string(),
                    12,
                    "fp".to_string(),
                    "mid".to_string(),
                    "medium".to_string(),
                ),
                input_path: "/abs/input.wav".to_string(),
                duration_sec: 1.0,
                cache_key: "key".to_string(),
                segments: vec![ExtractionSegment {
                    index: 0,
                    start_sec: 0.0,
                    end_sec: 1.0,
                    text: "hello".to_string(),
                }],
                voice_context: "none".to_string(),
            })
            .expect("serialize extraction"),
        )
        .expect("write extraction");
        let scanned = scan_extraction_artifacts(temp_dir.path()).expect("scan extraction");
        assert_eq!(scanned.len(), 1);
        assert_eq!(scanned[0].kind, ArtifactKind::Extraction);
        assert!(scanned[0].usable);
    }

    #[test]
    fn scan_review_artifacts_detects_review_candidates() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let run_dir = temp_dir.path().join("runs").join("run-a");
        fs::create_dir_all(&run_dir).expect("run dir");
        fs::write(
            run_dir.join("review.json"),
            serde_json::to_string_pretty(&ReviewArtifact {
                meta: ArtifactMeta::new(
                    "run-a".to_string(),
                    55,
                    "fp".to_string(),
                    "high".to_string(),
                    "large-v3".to_string(),
                ),
                source_extraction_json: "/abs/extraction.json".to_string(),
                cleaned_markdown: "# cleaned".to_string(),
                segment_count: 3,
                cleanup_failures: 0,
            })
            .expect("serialize review"),
        )
        .expect("write review");
        let scanned = scan_review_artifacts(temp_dir.path()).expect("scan review");
        assert_eq!(scanned.len(), 1);
        assert!(scanned[0].usable);
    }
}
