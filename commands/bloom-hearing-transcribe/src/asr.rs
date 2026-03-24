use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;

use anyhow::Context;
use anyhow::Result;
use bloom_hearing_contract::ResolutionTier;
use bloom_hearing_core::ExternalCommands;
use bloom_hearing_core::ExtractionSegment;
use bloom_hearing_core::VoiceContext;
use bloom_hearing_core::normalize_text_with_context;
use serde::Deserialize;

const EPSILON_SEC: f64 = 0.001;
const TRANSCRIBE_SAMPLE_RATE_HZ: i64 = 16_000;

pub(crate) struct TranscribeRequest<'a> {
    pub(crate) commands: &'a ExternalCommands,
    pub(crate) input_path: &'a Path,
    pub(crate) source_duration_sec: f64,
    pub(crate) effective_duration_sec: f64,
    pub(crate) scratch_dir: &'a Path,
    pub(crate) models_dir: &'a Path,
    pub(crate) resolution_tier: ResolutionTier,
    pub(crate) chunk_ranges: &'a [(f64, f64)],
    pub(crate) use_gpu: bool,
    pub(crate) voice_context: &'a VoiceContext,
}

struct ChunkContext<'a> {
    chunk_ranges: &'a [(f64, f64)],
    chunk_index: usize,
    chunk_start_sec: f64,
    chunk_end_sec: f64,
    effective_duration_sec: f64,
    voice_context: &'a VoiceContext,
}

#[derive(Debug, Deserialize)]
struct AsrRunnerPayload {
    segments: Vec<AsrRunnerSegment>,
}

#[derive(Debug, Deserialize)]
struct AsrRunnerSegment {
    start_sec: f64,
    end_sec: f64,
    text: String,
}

pub fn transcribe_segments(request: &TranscribeRequest<'_>) -> Result<Vec<ExtractionSegment>> {
    transcribe_segments_inner(request)
}

fn transcribe_segments_inner(request: &TranscribeRequest<'_>) -> Result<Vec<ExtractionSegment>> {
    fs::create_dir_all(request.scratch_dir).with_context(|| {
        format!(
            "failed to create transcription scratch directory: {}",
            request.scratch_dir.display()
        )
    })?;
    let mut segments = Vec::new();
    for (chunk_index, (chunk_start_sec, chunk_end_sec)) in request.chunk_ranges.iter().enumerate() {
        let chunk_duration_sec = (chunk_end_sec - chunk_start_sec).max(0.0);
        if chunk_duration_sec <= 0.0 {
            continue;
        }
        let chunk_audio_path = prepare_chunk_audio(
            request.commands,
            request.input_path,
            request.source_duration_sec,
            request.scratch_dir,
            chunk_index,
            *chunk_start_sec,
            *chunk_end_sec,
        )?;
        let payload = run_asr_runner(
            request.commands,
            &chunk_audio_path,
            request.scratch_dir,
            request.models_dir,
            request.resolution_tier,
            chunk_index,
            request.use_gpu,
        )?;
        let chunk_context = ChunkContext {
            chunk_ranges: request.chunk_ranges,
            chunk_index,
            chunk_start_sec: *chunk_start_sec,
            chunk_end_sec: *chunk_end_sec,
            effective_duration_sec: request.effective_duration_sec,
            voice_context: request.voice_context,
        };
        append_chunk_segments(&mut segments, payload, &chunk_context);
    }
    for (segment_index, segment) in segments.iter_mut().enumerate() {
        segment.index = segment_index as i64;
    }
    Ok(segments)
}

fn prepare_chunk_audio(
    commands: &ExternalCommands,
    input_path: &Path,
    source_duration_sec: f64,
    scratch_dir: &Path,
    chunk_index: usize,
    chunk_start_sec: f64,
    chunk_end_sec: f64,
) -> Result<PathBuf> {
    if chunk_covers_source(source_duration_sec, chunk_start_sec, chunk_end_sec) {
        return Ok(input_path.to_path_buf());
    }
    let chunk_duration_sec = (chunk_end_sec - chunk_start_sec).max(0.0);
    let chunk_audio_path = scratch_dir.join(format!("chunk-{chunk_index:04}.wav"));
    extract_audio_chunk(
        &commands.ffmpeg_command,
        input_path,
        &chunk_audio_path,
        chunk_start_sec,
        chunk_duration_sec,
    )?;
    Ok(chunk_audio_path)
}

fn chunk_covers_source(source_duration_sec: f64, chunk_start_sec: f64, chunk_end_sec: f64) -> bool {
    chunk_start_sec.abs() <= EPSILON_SEC
        && (source_duration_sec - chunk_end_sec).abs() <= EPSILON_SEC
}

fn extract_audio_chunk(
    ffmpeg_command: &str,
    input_path: &Path,
    output_path: &Path,
    chunk_start_sec: f64,
    chunk_duration_sec: f64,
) -> Result<()> {
    let start_text = format!("{chunk_start_sec:.3}");
    let duration_text = format!("{chunk_duration_sec:.3}");
    let sample_rate_text = TRANSCRIBE_SAMPLE_RATE_HZ.to_string();
    let output_path_text = output_path.to_string_lossy().to_string();
    let input_path_text = input_path.to_string_lossy().to_string();
    let output = Command::new(ffmpeg_command)
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-ss",
            &start_text,
            "-t",
            &duration_text,
            "-i",
            &input_path_text,
            "-vn",
            "-ac",
            "1",
            "-ar",
            &sample_rate_text,
            &output_path_text,
        ])
        .output()
        .with_context(|| {
            format!("failed to execute `{ffmpeg_command}` for audio chunk extraction")
        })?;
    if !output.status.success() {
        anyhow::bail!(
            "ffmpeg failed while preparing transcription chunk: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
    }
    Ok(())
}

fn run_asr_runner(
    commands: &ExternalCommands,
    input_path: &Path,
    scratch_dir: &Path,
    models_dir: &Path,
    resolution_tier: ResolutionTier,
    chunk_index: usize,
    use_gpu: bool,
) -> Result<AsrRunnerPayload> {
    let output_path = scratch_dir.join(format!("asr-{chunk_index:04}.json"));
    let input_path_text = input_path.to_string_lossy().to_string();
    let models_dir_text = models_dir.to_string_lossy().to_string();
    let output_path_text = output_path.to_string_lossy().to_string();
    let mut process = Command::new(&commands.python_command);
    process.args([
        "-m",
        "bloom_hearing.asr_runner",
        "--input",
        &input_path_text,
        "--model",
        resolution_tier.asr_model(),
        "--models-dir",
        &models_dir_text,
        "--output",
        &output_path_text,
    ]);
    if use_gpu {
        process.arg("--gpu");
    }
    let output = process.output().with_context(|| {
        format!(
            "failed to execute `{}` for transcription",
            commands.python_command
        )
    })?;
    if !output.status.success() {
        anyhow::bail!(
            "python ASR runner failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
    }
    let payload_text = fs::read_to_string(&output_path)
        .with_context(|| format!("failed to read ASR payload: {}", output_path.display()))?;
    serde_json::from_str(&payload_text)
        .with_context(|| format!("failed to parse ASR payload: {}", output_path.display()))
}

fn append_chunk_segments(
    collected: &mut Vec<ExtractionSegment>,
    payload: AsrRunnerPayload,
    chunk: &ChunkContext<'_>,
) {
    let visible_start_sec =
        previous_chunk_end(chunk.chunk_ranges, chunk.chunk_index).unwrap_or(chunk.chunk_start_sec);
    for segment in payload.segments {
        let mut absolute_start_sec = segment.start_sec + chunk.chunk_start_sec;
        let mut absolute_end_sec = segment.end_sec + chunk.chunk_start_sec;
        if absolute_end_sec > chunk.chunk_end_sec {
            absolute_end_sec = chunk.chunk_end_sec;
        }
        if absolute_end_sec > chunk.effective_duration_sec {
            absolute_end_sec = chunk.effective_duration_sec;
        }
        if absolute_end_sec <= visible_start_sec + EPSILON_SEC {
            continue;
        }
        if absolute_start_sec < visible_start_sec {
            absolute_start_sec = visible_start_sec;
        }
        if absolute_start_sec >= absolute_end_sec {
            continue;
        }
        let normalized_text = normalize_text_with_context(&segment.text, chunk.voice_context);
        if normalized_text.is_empty() {
            continue;
        }
        collected.push(ExtractionSegment {
            index: 0,
            start_sec: absolute_start_sec,
            end_sec: absolute_end_sec,
            text: normalized_text,
        });
    }
}

fn previous_chunk_end(chunk_ranges: &[(f64, f64)], chunk_index: usize) -> Option<f64> {
    if chunk_index == 0 {
        return None;
    }
    chunk_ranges
        .get(chunk_index - 1)
        .map(|(_, end_sec)| *end_sec)
}

#[cfg(test)]
mod tests {
    use super::chunk_covers_source;

    #[test]
    fn source_cover_detection_is_stable() {
        assert!(chunk_covers_source(12.5, 0.0, 12.5));
        assert!(chunk_covers_source(12.5, 0.0005, 12.5004));
        assert!(!chunk_covers_source(12.5, 0.0, 6.0));
        assert!(!chunk_covers_source(12.5, 1.0, 12.5));
    }
}
