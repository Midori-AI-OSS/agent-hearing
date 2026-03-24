mod asr;

use std::path::Path;
use std::path::PathBuf;

use bloom_hearing_config::bootstrap_and_load;
use bloom_hearing_config::bootstrap_and_load_from_home;
use bloom_hearing_contract::CODE_INPUT_INVALID;
use bloom_hearing_contract::CODE_RESOLUTION_INVALID;
use bloom_hearing_contract::ContractFailure;
use bloom_hearing_contract::SuccessEnvelope;
use bloom_hearing_core::CommandOutput;
use bloom_hearing_core::ExternalCommands;
use bloom_hearing_core::ExtractionArtifact;
use bloom_hearing_core::ManagedRun;
use bloom_hearing_core::PipelineArtifact;
use bloom_hearing_core::RunMetadataArtifact;
use bloom_hearing_core::TranscribeCacheKeyInput;
use bloom_hearing_core::build_cache_key;
use bloom_hearing_core::compute_chunk_ranges;
use bloom_hearing_core::default_asr_model;
use bloom_hearing_core::default_missing_artifacts;
use bloom_hearing_core::format_json_pretty;
use bloom_hearing_core::inspect_media_duration;
use bloom_hearing_core::load_voice_context;
use bloom_hearing_core::sha256_file;
use clap::Parser;
use serde::Serialize;
use serde_json::json;

use asr::TranscribeRequest;
use asr::transcribe_segments;

pub const COMMAND_NAME: &str = "transcribe";

#[derive(Parser, Debug)]
struct Cli {
    #[arg(long)]
    input: String,

    #[arg(long)]
    resolution: Option<String>,

    #[arg(long, default_value_t = 0.0)]
    max_seconds: f64,

    #[arg(long, default_value_t = 60.0)]
    chunk_target_sec: f64,

    #[arg(long, default_value_t = 15.0)]
    chunk_min_sec: f64,

    #[arg(long, default_value_t = 90.0)]
    chunk_max_sec: f64,

    #[arg(long, default_value_t = 1.0)]
    chunk_overlap_sec: f64,

    #[arg(long, default_value_t = -38.0)]
    silence_threshold_db: f64,

    #[arg(long, default_value_t = 0.5)]
    min_silence_sec: f64,

    #[arg(long, default_value_t = false)]
    gpu: bool,

    #[arg(long, default_value_t = false)]
    skip_diarization: bool,

    #[arg(long, default_value_t = false)]
    refresh_cache: bool,

    #[arg(long, default_value = "json")]
    format: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TranscribeResult {
    pub chunk_count: i64,
    pub duration_sec: f64,
    pub cache_key: String,
    pub resolution_tier: String,
    pub asr_model: String,
}

pub fn run_cli(arguments: &[String]) -> CommandOutput {
    run_with_dependencies(arguments, &ExternalCommands::default(), None)
}

pub fn run_with_dependencies(
    arguments: &[String],
    commands: &ExternalCommands,
    home_override: Option<&Path>,
) -> CommandOutput {
    let mut clap_arguments = vec![COMMAND_NAME.to_string()];
    clap_arguments.extend(arguments.iter().cloned());
    let cli = match Cli::try_parse_from(clap_arguments) {
        Ok(cli) => cli,
        Err(error) => {
            return CommandOutput::failure(2, String::new(), format!("{error}\n"));
        }
    };
    run_parsed(cli, commands, home_override)
}

fn run_parsed(
    cli: Cli,
    commands: &ExternalCommands,
    home_override: Option<&Path>,
) -> CommandOutput {
    let run = match home_override {
        Some(home_dir) => ManagedRun::bootstrap_from_home(COMMAND_NAME, home_dir),
        None => ManagedRun::bootstrap(COMMAND_NAME),
    };
    let run = match run {
        Ok(run) => run,
        Err(error) => {
            return simple_failure(
                1,
                &format!("failed to bootstrap transcribe runtime: {error}\n"),
            );
        }
    };
    if cli.format != "json" && cli.format != "text" {
        let failure = ContractFailure::usage(
            bloom_hearing_contract::CODE_USAGE_INVALID,
            format!("unsupported format `{}`; expected json or text", cli.format),
        );
        return emit_failure(&run, &cli.format, failure);
    }

    let input_path = PathBuf::from(&cli.input);
    if !input_path.is_absolute() {
        let failure =
            ContractFailure::usage(CODE_INPUT_INVALID, "--input must be an absolute path");
        return emit_failure(&run, &cli.format, failure);
    }
    if !input_path.exists() {
        let failure = ContractFailure::runtime(
            CODE_INPUT_INVALID,
            format!("input file does not exist: {}", input_path.display()),
        );
        return emit_failure(&run, &cli.format, failure);
    }

    let loaded_and_bootstrap = match home_override {
        Some(home_dir) => bootstrap_and_load_from_home(home_dir),
        None => bootstrap_and_load(),
    };
    let (loaded, _) = match loaded_and_bootstrap {
        Ok(result) => result,
        Err(error) => {
            let failure = bloom_hearing_config::config_failure(error);
            return emit_failure(&run, &cli.format, failure);
        }
    };

    let resolution_tier = match cli
        .resolution
        .as_deref()
        .unwrap_or(&loaded.raw.transcribe_defaults.resolution_tier)
        .parse::<bloom_hearing_contract::ResolutionTier>()
    {
        Ok(resolution_tier) => resolution_tier,
        Err(_) => {
            let failure = ContractFailure::usage(
                CODE_RESOLUTION_INVALID,
                "resolution must be one of mini|low|mid|high",
            );
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let input_fingerprint = match sha256_file(&input_path) {
        Ok(input_fingerprint) => input_fingerprint,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let duration_sec = match inspect_media_duration(&commands.ffprobe_command, &input_path) {
        Ok(duration_sec) => duration_sec,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let effective_duration = if cli.max_seconds > 0.0 {
        duration_sec.min(cli.max_seconds)
    } else {
        duration_sec
    };
    let cache_input = TranscribeCacheKeyInput {
        input_fingerprint: input_fingerprint.clone(),
        resolution_tier: resolution_tier.as_str().to_string(),
        max_seconds: cli.max_seconds,
        chunk_target_sec: cli.chunk_target_sec,
        chunk_min_sec: cli.chunk_min_sec,
        chunk_max_sec: cli.chunk_max_sec,
        chunk_overlap_sec: cli.chunk_overlap_sec,
        silence_threshold_db: cli.silence_threshold_db,
        min_silence_sec: cli.min_silence_sec,
        gpu: cli.gpu,
        skip_diarization: cli.skip_diarization,
        refresh_cache: cli.refresh_cache,
    };
    let cache_key = match build_cache_key(&cache_input) {
        Ok(cache_key) => cache_key,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let cache_dir = loaded.paths.cache_dir.join(&cache_key);
    if let Err(error) = std::fs::create_dir_all(&cache_dir) {
        let failure = ContractFailure::runtime(
            CODE_INPUT_INVALID,
            format!("failed to create cache directory: {error}"),
        );
        return emit_failure(&run, &cli.format, failure);
    }
    let extraction_path = cache_dir.join("extraction.json");
    let voice_context =
        match load_voice_context(&loaded.paths.voices_dir, &loaded.paths.profiles_dir) {
            Ok(voice_context) => voice_context,
            Err(error) => {
                let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
                return emit_failure(&run, &cli.format, failure);
            }
        };
    let chunk_ranges = compute_chunk_ranges(
        effective_duration,
        cli.chunk_target_sec,
        cli.chunk_min_sec,
        cli.chunk_max_sec,
        cli.chunk_overlap_sec,
    );
    let models_dir = loaded.paths.root_dir.join("models").join("faster-whisper");
    let scratch_dir = run.run_dir.join("asr");
    let transcribe_request = TranscribeRequest {
        commands,
        input_path: &input_path,
        source_duration_sec: duration_sec,
        effective_duration_sec: effective_duration,
        scratch_dir: &scratch_dir,
        models_dir: &models_dir,
        resolution_tier,
        chunk_ranges: &chunk_ranges,
        use_gpu: cli.gpu,
        voice_context: &voice_context,
    };
    let segments = match transcribe_segments(&transcribe_request) {
        Ok(segments) => segments,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let extraction = ExtractionArtifact {
        meta: bloom_hearing_core::ArtifactMeta::new(
            run.meta.run_id.clone(),
            run.meta.timestamp_unix,
            input_fingerprint.clone(),
            resolution_tier.as_str().to_string(),
            default_asr_model(resolution_tier).to_string(),
        ),
        input_path: input_path.to_string_lossy().to_string(),
        duration_sec: effective_duration,
        cache_key: cache_key.clone(),
        segments: segments.clone(),
        voice_context: voice_context.summary.clone(),
    };
    if let Err(error) = run.write_json(&extraction_path, &extraction) {
        let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
        return emit_failure(&run, &cli.format, failure);
    }
    let metadata = RunMetadataArtifact {
        command: COMMAND_NAME.to_string(),
        run_id: run.meta.run_id.clone(),
        timestamp_unix: run.meta.timestamp_unix,
        input_fingerprint: input_fingerprint.clone(),
        resolution_tier: resolution_tier.as_str().to_string(),
        asr_model: default_asr_model(resolution_tier).to_string(),
    };
    if let Err(error) = run.write_json(&run.meta_path, &metadata) {
        let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
        return emit_failure(&run, &cli.format, failure);
    }
    let result = TranscribeResult {
        chunk_count: chunk_ranges.len() as i64,
        duration_sec: effective_duration,
        cache_key: cache_key.clone(),
        resolution_tier: resolution_tier.as_str().to_string(),
        asr_model: default_asr_model(resolution_tier).to_string(),
    };
    let mut artifacts =
        default_missing_artifacts(&["extraction_json", "pipeline_json", "meta_json"]);
    artifacts.insert(
        "extraction_json".to_string(),
        extraction_path.to_string_lossy().to_string(),
    );
    artifacts.insert(
        "pipeline_json".to_string(),
        run.pipeline_path.to_string_lossy().to_string(),
    );
    artifacts.insert(
        "meta_json".to_string(),
        run.meta_path.to_string_lossy().to_string(),
    );
    let pipeline = PipelineArtifact {
        meta: bloom_hearing_core::ArtifactMeta::new(
            run.meta.run_id.clone(),
            run.meta.timestamp_unix,
            input_fingerprint,
            resolution_tier.as_str().to_string(),
            default_asr_model(resolution_tier).to_string(),
        ),
        command: COMMAND_NAME.to_string(),
        result: json!({
            "chunk_count": result.chunk_count,
            "duration_sec": result.duration_sec,
            "cache_key": result.cache_key,
            "resolution_tier": result.resolution_tier,
            "asr_model": result.asr_model,
        }),
        artifacts: artifacts.clone(),
    };
    if let Err(error) = run.write_json(&run.pipeline_path, &pipeline) {
        let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
        return emit_failure(&run, &cli.format, failure);
    }
    let envelope = SuccessEnvelope {
        ok: true,
        command: COMMAND_NAME.to_string(),
        meta: run.meta.clone(),
        result,
        artifacts,
        warnings: Vec::new(),
    };
    emit_success(&cli.format, &envelope)
}

fn emit_success(format: &str, envelope: &SuccessEnvelope<TranscribeResult>) -> CommandOutput {
    if format == "json" {
        let stdout = match format_json_pretty(envelope) {
            Ok(stdout) => format!("{stdout}\n"),
            Err(error) => {
                return simple_failure(
                    1,
                    &format!("failed to serialize transcribe json: {error}\n"),
                );
            }
        };
        return CommandOutput::success(stdout);
    }
    let stdout = format!(
        "transcribe ok: resolution={} chunks={} duration_sec={:.3}\ncache_key={}\n",
        envelope.result.resolution_tier,
        envelope.result.chunk_count,
        envelope.result.duration_sec,
        envelope.result.cache_key,
    );
    CommandOutput::success(stdout)
}

fn emit_failure(run: &ManagedRun, format: &str, failure: ContractFailure) -> CommandOutput {
    let envelope = match run.write_error_envelope(&failure) {
        Ok(envelope) => envelope,
        Err(error) => {
            return simple_failure(
                failure.exit_code,
                &format!(
                    "failed to write error envelope: {error}\n{}\n",
                    failure.error.message
                ),
            );
        }
    };
    if format == "json" {
        let stdout = match format_json_pretty(&envelope) {
            Ok(stdout) => format!("{stdout}\n"),
            Err(error) => {
                return simple_failure(
                    1,
                    &format!("failed to serialize transcribe error json: {error}\n"),
                );
            }
        };
        return CommandOutput::failure(failure.exit_code, stdout, String::new());
    }
    let stderr = format!(
        "transcribe failed [{}]: {}\n",
        envelope.error.code, envelope.error.message
    );
    CommandOutput::failure(failure.exit_code, String::new(), stderr)
}

fn simple_failure(exit_code: i32, stderr: &str) -> CommandOutput {
    CommandOutput::failure(exit_code, String::new(), stderr.to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::run_with_dependencies;
    use bloom_hearing_core::ExternalCommands;
    use serde_json::Value;

    #[test]
    fn transcribe_writes_lane_tagged_artifacts() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(&home_dir).expect("home dir");
        let input_path = temp_dir.path().join("input.wav");
        fs::write(&input_path, b"fake-wave-data").expect("write input");
        let script_path = temp_dir.path().join("fake-ffprobe.sh");
        fs::write(
            &script_path,
            "#!/bin/sh\nprintf '{\"format\":{\"duration\":\"12.5\"}}'",
        )
        .expect("write ffprobe script");
        let fake_python = temp_dir.path().join("fake-python.sh");
        fs::write(
            &fake_python,
            r#"#!/bin/sh
out=""
while [ $# -gt 0 ]; do
  if [ "$1" = "--output" ]; then
    out="$2"
    shift 2
    continue
  fi
  shift
done
printf '%s\n' '{"segments":[{"start_sec":0.0,"end_sec":1.25,"text":"Henry says hello"}]}' > "$out"
"#,
        )
        .expect("write fake python script");
        let mut permissions = fs::metadata(&script_path)
            .expect("script metadata")
            .permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            permissions.set_mode(0o755);
            fs::set_permissions(&script_path, permissions).expect("set permissions");
            let mut python_permissions = fs::metadata(&fake_python)
                .expect("python metadata")
                .permissions();
            python_permissions.set_mode(0o755);
            fs::set_permissions(&fake_python, python_permissions).expect("set python permissions");
        }
        let commands = ExternalCommands {
            ffmpeg_command: "/bin/sh".to_string(),
            ffprobe_command: script_path.to_string_lossy().to_string(),
            git_command: "/bin/sh".to_string(),
            opencode_command: "/bin/sh".to_string(),
            python_command: fake_python.to_string_lossy().to_string(),
            os_name: "linux".to_string(),
        };
        let output = run_with_dependencies(
            &[
                "--input".to_string(),
                input_path.to_string_lossy().to_string(),
                "--resolution".to_string(),
                "high".to_string(),
            ],
            &commands,
            Some(&home_dir),
        );
        assert_eq!(output.exit_code, 0);
        assert!(output.stdout.contains("\"resolution_tier\": \"high\""));
        let payload: Value = serde_json::from_str(&output.stdout).expect("parse transcribe json");
        let extraction_path = payload["artifacts"]["extraction_json"]
            .as_str()
            .expect("extraction path");
        let extraction_text =
            fs::read_to_string(extraction_path).expect("read extraction artifact");
        assert!(extraction_text.contains("Henry says hello"));
        assert!(!extraction_text.contains("fingerprint="));
        assert!(home_dir.join(".midoriai/bloom-hearing/artifacts").exists());
        assert!(home_dir.join(".midoriai/bloom-hearing/cache").exists());
    }
}
