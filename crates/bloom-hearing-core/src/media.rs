use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::Context;
use anyhow::Result;
use bloom_hearing_contract::ResolutionTier;
use serde::Serialize;
use serde_json::Value;
use sha2::Digest;
use sha2::Sha256;

#[derive(Clone, Debug, Serialize)]
pub struct TranscribeCacheKeyInput {
    pub input_fingerprint: String,
    pub resolution_tier: String,
    pub max_seconds: f64,
    pub chunk_target_sec: f64,
    pub chunk_min_sec: f64,
    pub chunk_max_sec: f64,
    pub chunk_overlap_sec: f64,
    pub silence_threshold_db: f64,
    pub min_silence_sec: f64,
    pub gpu: bool,
    pub skip_diarization: bool,
    pub refresh_cache: bool,
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let bytes =
        fs::read(path).with_context(|| format!("failed to read input file: {}", path.display()))?;
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    Ok(hex::encode(hasher.finalize()))
}

pub fn build_cache_key(input: &TranscribeCacheKeyInput) -> Result<String> {
    let canonical =
        serde_json::to_vec(input).context("failed to serialize transcribe cache input")?;
    let mut hasher = Sha256::new();
    hasher.update(canonical);
    Ok(hex::encode(hasher.finalize()))
}

pub fn inspect_media_duration(ffprobe_command: &str, input_path: &Path) -> Result<f64> {
    let output = Command::new(ffprobe_command)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "json",
            &input_path.to_string_lossy(),
        ])
        .output()
        .with_context(|| format!("failed to execute `{ffprobe_command}`"))?;
    if !output.status.success() {
        anyhow::bail!(
            "ffprobe failed for {}: {}",
            input_path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )
    }
    let value: Value =
        serde_json::from_slice(&output.stdout).context("failed to parse ffprobe json output")?;
    let duration_text = value
        .get("format")
        .and_then(|format| format.get("duration"))
        .and_then(Value::as_str)
        .context("ffprobe output did not include format.duration")?;
    let duration = duration_text
        .parse::<f64>()
        .with_context(|| format!("ffprobe duration was not a valid float: {duration_text}"))?;
    Ok(duration.max(0.0))
}

pub fn compute_chunk_ranges(
    duration_sec: f64,
    chunk_target_sec: f64,
    chunk_min_sec: f64,
    chunk_max_sec: f64,
    chunk_overlap_sec: f64,
) -> Vec<(f64, f64)> {
    if duration_sec <= 0.0 {
        return vec![(0.0, 0.0)];
    }
    let effective_target = chunk_target_sec.clamp(
        chunk_min_sec.max(0.1),
        chunk_max_sec.max(chunk_min_sec.max(0.1)),
    );
    let effective_overlap = chunk_overlap_sec.max(0.0).min(effective_target / 2.0);
    let advance = (effective_target - effective_overlap).max(0.1);
    let mut ranges = Vec::new();
    let mut start = 0.0;
    while start < duration_sec {
        let end = (start + effective_target).min(duration_sec);
        ranges.push((start, end));
        if end >= duration_sec {
            break;
        }
        start = (start + advance).min(duration_sec);
    }
    if ranges.is_empty() {
        ranges.push((0.0, duration_sec));
    }
    ranges
}

pub fn default_asr_model(tier: ResolutionTier) -> &'static str {
    tier.asr_model()
}

#[cfg(test)]
mod tests {
    use bloom_hearing_contract::ResolutionTier;

    use super::compute_chunk_ranges;
    use super::default_asr_model;

    #[test]
    fn chunk_ranges_are_deterministic() {
        assert_eq!(
            compute_chunk_ranges(0.0, 60.0, 15.0, 90.0, 1.0),
            vec![(0.0, 0.0)]
        );
        assert_eq!(
            compute_chunk_ranges(120.0, 60.0, 15.0, 90.0, 1.0),
            vec![(0.0, 60.0), (59.0, 119.0), (118.0, 120.0)]
        );
    }

    #[test]
    fn asr_model_mapping_matches_contract() {
        assert_eq!(default_asr_model(ResolutionTier::Mini), "tiny");
        assert_eq!(default_asr_model(ResolutionTier::Low), "small");
        assert_eq!(default_asr_model(ResolutionTier::Mid), "medium");
        assert_eq!(default_asr_model(ResolutionTier::High), "large-v3");
    }
}
