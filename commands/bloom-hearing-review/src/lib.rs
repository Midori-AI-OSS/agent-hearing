use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use bloom_hearing_config::bootstrap_and_load;
use bloom_hearing_config::bootstrap_and_load_from_home;
use bloom_hearing_contract::CODE_INPUT_INVALID;
use bloom_hearing_contract::CODE_LRM_EXECUTION_FAILED;
use bloom_hearing_contract::CODE_RESOLUTION_ARTIFACT_MISMATCH;
use bloom_hearing_contract::CODE_RESOLUTION_INVALID;
use bloom_hearing_contract::CODE_RESOLUTION_SOURCE_MISSING;
use bloom_hearing_contract::ContractFailure;
use bloom_hearing_contract::SelectionMode;
use bloom_hearing_contract::SuccessEnvelope;
use bloom_hearing_contract::WarningEntry;
use bloom_hearing_core::ArtifactMeta;
use bloom_hearing_core::CommandOutput;
use bloom_hearing_core::ExternalCommands;
use bloom_hearing_core::ExtractionArtifact;
use bloom_hearing_core::ManagedRun;
use bloom_hearing_core::PipelineArtifact;
use bloom_hearing_core::ReviewArtifact;
use bloom_hearing_core::RunMetadataArtifact;
use bloom_hearing_core::candidate_cmp;
use bloom_hearing_core::format_json_pretty;
use bloom_hearing_core::load_extraction_artifact;
use bloom_hearing_core::scan_extraction_artifacts;
use bloom_hearing_core::sha256_file;
use bloom_hearing_opencode::OpencodeError;
use bloom_hearing_opencode::OpencodeRunRequest;
use bloom_hearing_opencode::resolve_reasoning_variant;
use bloom_hearing_opencode::run_prompt;
use bloom_hearing_prompts::PromptSet;
use bloom_hearing_prompts::render_template;
use clap::Parser;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

pub const COMMAND_NAME: &str = "review";

#[derive(Parser, Debug)]
struct Cli {
    #[arg(long)]
    input: String,

    #[arg(long)]
    resolution: Option<String>,

    #[arg(long, default_value = "markdown")]
    format: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct ReviewResult {
    pub segment_count: i64,
    pub cleanup_failures: i64,
    pub resolution_tier: String,
    pub resolution_selection_mode: String,
    pub requested_resolution_tier: Option<String>,
    pub selected_resolution_tier: String,
    pub input_fingerprint: String,
}

#[derive(Clone, Debug)]
struct SelectedExtraction {
    artifact_path: PathBuf,
    artifact: ExtractionArtifact,
    selected_tier: bloom_hearing_contract::ResolutionTier,
    selection_mode: SelectionMode,
    warnings: Vec<WarningEntry>,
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
        Err(error) => return CommandOutput::failure(2, String::new(), format!("{error}\n")),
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
            return simple_failure(1, &format!("failed to bootstrap review runtime: {error}\n"));
        }
    };
    if cli.format != "json" && cli.format != "markdown" {
        let failure = ContractFailure::usage(
            bloom_hearing_contract::CODE_USAGE_INVALID,
            format!(
                "unsupported format `{}`; expected markdown or json",
                cli.format
            ),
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
            return emit_failure(
                &run,
                &cli.format,
                bloom_hearing_config::config_failure(error),
            );
        }
    };

    let input_fingerprint = match sha256_file(&input_path) {
        Ok(input_fingerprint) => input_fingerprint,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let selection = match select_extraction(
        &loaded.paths.cache_dir,
        &input_fingerprint,
        cli.resolution.as_deref(),
    ) {
        Ok(selection) => selection,
        Err(failure) => return emit_failure(&run, &cli.format, failure),
    };
    let prompt_set = match PromptSet::load(&loaded) {
        Ok(prompt_set) => prompt_set,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string());
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let prompt = render_template(
        &prompt_set.review,
        &[
            (
                "input_fingerprint",
                selection.artifact.meta.input_fingerprint.clone(),
            ),
            (
                "resolution_tier",
                selection.selected_tier.as_str().to_string(),
            ),
            ("asr_model", selection.artifact.meta.asr_model.clone()),
            ("voice_context", selection.artifact.voice_context.clone()),
            (
                "segments_json",
                serde_json::to_string_pretty(&selection.artifact.segments)
                    .unwrap_or_else(|_| "[]".to_string()),
            ),
        ],
    );
    let variant = resolve_reasoning_variant(&loaded.raw.lrm.review_reasoning_target);
    let retry_count = loaded.raw.lrm.opencode_retry_count_usize();
    let response = match run_prompt(&OpencodeRunRequest {
        command_path: commands.opencode_command.clone(),
        model: loaded.raw.lrm.review_model.clone(),
        prompt,
        variant,
        retry_count,
    }) {
        Ok(response) => response,
        Err(error) => {
            let failure = lrm_execution_failure(error);
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let cleaned_markdown = response.text.trim().to_string();
    let review_json_path = run.run_dir.join("review.json");
    let cleaned_markdown_path = run.run_dir.join("cleaned.md");
    let review_artifact = ReviewArtifact {
        meta: ArtifactMeta::new(
            run.meta.run_id.clone(),
            run.meta.timestamp_unix,
            selection.artifact.meta.input_fingerprint.clone(),
            selection.selected_tier.as_str().to_string(),
            selection.artifact.meta.asr_model.clone(),
        ),
        source_extraction_json: selection.artifact_path.to_string_lossy().to_string(),
        cleaned_markdown: cleaned_markdown.clone(),
        segment_count: selection.artifact.segments.len() as i64,
        cleanup_failures: 0,
    };
    if let Err(error) = run.write_json(&review_json_path, &review_artifact) {
        let failure = ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string());
        return emit_failure(&run, &cli.format, failure);
    }
    if let Err(error) = run.write_text(&cleaned_markdown_path, &cleaned_markdown) {
        let failure = ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string());
        return emit_failure(&run, &cli.format, failure);
    }
    let run_metadata = RunMetadataArtifact {
        command: COMMAND_NAME.to_string(),
        run_id: run.meta.run_id.clone(),
        timestamp_unix: run.meta.timestamp_unix,
        input_fingerprint: selection.artifact.meta.input_fingerprint.clone(),
        resolution_tier: selection.selected_tier.as_str().to_string(),
        asr_model: selection.artifact.meta.asr_model.clone(),
    };
    if let Err(error) = run.write_json(&run.meta_path, &run_metadata) {
        let failure = ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string());
        return emit_failure(&run, &cli.format, failure);
    }
    let result = ReviewResult {
        segment_count: selection.artifact.segments.len() as i64,
        cleanup_failures: 0,
        resolution_tier: selection.selected_tier.as_str().to_string(),
        resolution_selection_mode: selection.selection_mode.as_str().to_string(),
        requested_resolution_tier: cli.resolution.clone(),
        selected_resolution_tier: selection.selected_tier.as_str().to_string(),
        input_fingerprint: selection.artifact.meta.input_fingerprint.clone(),
    };
    let mut artifacts = BTreeMap::new();
    artifacts.insert(
        "review_json".to_string(),
        review_json_path.to_string_lossy().to_string(),
    );
    artifacts.insert(
        "cleaned_markdown".to_string(),
        cleaned_markdown_path.to_string_lossy().to_string(),
    );
    artifacts.insert(
        "pipeline_json".to_string(),
        run.pipeline_path.to_string_lossy().to_string(),
    );
    let pipeline = PipelineArtifact {
        meta: review_artifact.meta.clone(),
        command: COMMAND_NAME.to_string(),
        result: serde_json::to_value(&result).unwrap_or(Value::Null),
        artifacts: artifacts.clone(),
    };
    if let Err(error) = run.write_json(&run.pipeline_path, &pipeline) {
        let failure = ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string());
        return emit_failure(&run, &cli.format, failure);
    }
    let envelope = SuccessEnvelope {
        ok: true,
        command: COMMAND_NAME.to_string(),
        meta: run.meta.clone(),
        result,
        artifacts,
        warnings: selection.warnings,
    };
    emit_success(&cli.format, &cleaned_markdown, &envelope)
}

fn select_extraction(
    cache_dir: &Path,
    input_fingerprint: &str,
    requested_resolution: Option<&str>,
) -> Result<SelectedExtraction, ContractFailure> {
    let requested_tier = match requested_resolution {
        Some(value) => Some(
            value
                .parse::<bloom_hearing_contract::ResolutionTier>()
                .map_err(|_| {
                    ContractFailure::usage(
                        CODE_RESOLUTION_INVALID,
                        "resolution must be one of mini|low|mid|high",
                    )
                })?,
        ),
        None => None,
    };
    let scanned = scan_extraction_artifacts(cache_dir)
        .map_err(|error| ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string()))?;
    let same_input = scanned
        .into_iter()
        .filter(|candidate| candidate.input_fingerprint.as_deref() == Some(input_fingerprint))
        .collect::<Vec<_>>();
    if let Some(requested_tier) = requested_tier {
        let mut same_tier = same_input
            .iter()
            .filter(|candidate| {
                candidate.usable && candidate.resolution_tier == Some(requested_tier)
            })
            .cloned()
            .collect::<Vec<_>>();
        same_tier.sort_by(candidate_cmp);
        if let Some(candidate) = same_tier.into_iter().next() {
            return load_selected_candidate(
                candidate.path,
                requested_tier,
                SelectionMode::Explicit,
                Vec::new(),
                input_fingerprint,
                Some(requested_tier),
            );
        }
        if let Some(candidate) = same_input
            .iter()
            .find(|candidate| candidate.resolution_tier_raw.is_some())
        {
            return Err(mismatch_failure(
                Some(requested_tier),
                requested_tier,
                candidate.resolution_tier_raw.as_deref(),
                Some(&candidate.path),
            ));
        }
        return Err(source_missing_failure(
            Some(requested_tier),
            input_fingerprint,
        ));
    }

    for tier in bloom_hearing_contract::ResolutionTier::ORDER_DESC {
        let mut candidates = same_input
            .iter()
            .filter(|candidate| candidate.usable && candidate.resolution_tier == Some(tier))
            .cloned()
            .collect::<Vec<_>>();
        candidates.sort_by(candidate_cmp);
        if let Some(candidate) = candidates.into_iter().next() {
            let warning = implicit_warning(COMMAND_NAME, input_fingerprint, tier, "artifacts");
            return load_selected_candidate(
                candidate.path,
                tier,
                SelectionMode::Implicit,
                vec![warning],
                input_fingerprint,
                None,
            );
        }
    }
    Err(source_missing_failure(None, input_fingerprint))
}

fn load_selected_candidate(
    path: PathBuf,
    selected_tier: bloom_hearing_contract::ResolutionTier,
    selection_mode: SelectionMode,
    warnings: Vec<WarningEntry>,
    input_fingerprint: &str,
    requested_tier: Option<bloom_hearing_contract::ResolutionTier>,
) -> Result<SelectedExtraction, ContractFailure> {
    let artifact = load_extraction_artifact(&path).map_err(|error| {
        ContractFailure::runtime(CODE_RESOLUTION_ARTIFACT_MISMATCH, error.to_string())
    })?;
    if artifact.meta.input_fingerprint != input_fingerprint {
        return Err(mismatch_failure(
            requested_tier,
            selected_tier,
            Some(&artifact.meta.resolution_tier),
            Some(&path),
        ));
    }
    let artifact_tier = artifact
        .meta
        .resolution_tier
        .parse::<bloom_hearing_contract::ResolutionTier>()
        .map_err(|_| {
            mismatch_failure(
                requested_tier,
                selected_tier,
                Some(&artifact.meta.resolution_tier),
                Some(&path),
            )
        })?;
    if artifact_tier != selected_tier {
        return Err(mismatch_failure(
            requested_tier,
            selected_tier,
            Some(&artifact.meta.resolution_tier),
            Some(&path),
        ));
    }
    Ok(SelectedExtraction {
        artifact_path: path,
        artifact,
        selected_tier,
        selection_mode,
        warnings,
    })
}

fn source_missing_failure(
    requested_tier: Option<bloom_hearing_contract::ResolutionTier>,
    input_fingerprint: &str,
) -> ContractFailure {
    let mut failure = ContractFailure::runtime(
        CODE_RESOLUTION_SOURCE_MISSING,
        match requested_tier {
            Some(tier) => format!("No extraction source found for resolution tier `{}`. {}", tier.as_str(), tier.rerun_hint()),
            None => "No eligible extraction source found. Rerun `transcribe --resolution <tier>` for this input.".to_string(),
        },
    );
    failure
        .error
        .details
        .insert("input_fingerprint".to_string(), json!(input_fingerprint));
    if let Some(tier) = requested_tier {
        failure.error.details.insert(
            "requested_resolution_tier".to_string(),
            json!(tier.as_str()),
        );
    } else {
        failure
            .error
            .details
            .insert("requested_resolution_tier".to_string(), Value::Null);
    }
    failure
}

fn mismatch_failure(
    requested_tier: Option<bloom_hearing_contract::ResolutionTier>,
    selected_tier: bloom_hearing_contract::ResolutionTier,
    artifact_tier: Option<&str>,
    artifact_path: Option<&Path>,
) -> ContractFailure {
    let mut failure = ContractFailure::runtime(
        CODE_RESOLUTION_ARTIFACT_MISMATCH,
        "Located extraction artifact metadata did not match the selected resolution tier.",
    );
    failure.error.details.insert(
        "requested_resolution_tier".to_string(),
        requested_tier
            .map(|tier| json!(tier.as_str()))
            .unwrap_or(Value::Null),
    );
    failure.error.details.insert(
        "selected_resolution_tier".to_string(),
        json!(selected_tier.as_str()),
    );
    failure.error.details.insert(
        "artifact_resolution_tier".to_string(),
        artifact_tier.map(|tier| json!(tier)).unwrap_or(Value::Null),
    );
    if let Some(artifact_path) = artifact_path {
        failure.error.details.insert(
            "artifact_path".to_string(),
            json!(artifact_path.to_string_lossy().to_string()),
        );
    }
    failure
}

fn implicit_warning(
    command: &str,
    input_fingerprint: &str,
    selected_tier: bloom_hearing_contract::ResolutionTier,
    selected_source: &str,
) -> WarningEntry {
    let mut details = BTreeMap::new();
    details.insert("command".to_string(), json!(command));
    details.insert("input_fingerprint".to_string(), json!(input_fingerprint));
    details.insert("requested_resolution_tier".to_string(), Value::Null);
    details.insert(
        "selected_resolution_tier".to_string(),
        json!(selected_tier.as_str()),
    );
    details.insert(
        "candidate_tier_order".to_string(),
        json!(["high", "mid", "low", "mini"]),
    );
    details.insert("selected_source".to_string(), json!(selected_source));
    WarningEntry {
        code: "IMPLICIT_RESOLUTION_SELECTED".to_string(),
        message: format!(
            "Implicit resolution tier selection chose `{}`.",
            selected_tier.as_str()
        ),
        details,
    }
}

fn lrm_execution_failure(error: anyhow::Error) -> ContractFailure {
    if let Some(opencode_error) = error.downcast_ref::<OpencodeError>() {
        return ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, opencode_error.message.clone())
            .with_detail("opencode", opencode_error.diagnostics_value());
    }
    ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string())
}

fn emit_success(
    format: &str,
    cleaned_markdown: &str,
    envelope: &SuccessEnvelope<ReviewResult>,
) -> CommandOutput {
    if format == "json" {
        let stdout = match format_json_pretty(envelope) {
            Ok(stdout) => format!("{stdout}\n"),
            Err(error) => {
                return simple_failure(1, &format!("failed to serialize review json: {error}\n"));
            }
        };
        return CommandOutput::success(stdout);
    }
    CommandOutput::success(format!("{cleaned_markdown}\n"))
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
                    &format!("failed to serialize review error json: {error}\n"),
                );
            }
        };
        return CommandOutput::failure(failure.exit_code, stdout, String::new());
    }
    let stderr = format!(
        "review failed [{}]: {}\n",
        envelope.error.code, envelope.error.message
    );
    CommandOutput::failure(failure.exit_code, String::new(), stderr)
}

fn simple_failure(exit_code: i32, stderr: &str) -> CommandOutput {
    CommandOutput::failure(exit_code, String::new(), stderr.to_string())
}

#[cfg(test)]
mod tests;
