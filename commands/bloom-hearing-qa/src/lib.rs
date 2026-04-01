mod selection;

use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use bloom_hearing_config::bootstrap_and_load;
use bloom_hearing_config::bootstrap_and_load_from_home;
use bloom_hearing_contract::CODE_INPUT_INVALID;
use bloom_hearing_contract::CODE_LRM_EXECUTION_FAILED;
use bloom_hearing_contract::ContractFailure;
use bloom_hearing_contract::SuccessEnvelope;
use bloom_hearing_core::ArtifactMeta;
use bloom_hearing_core::CommandOutput;
use bloom_hearing_core::ExternalCommands;
use bloom_hearing_core::ManagedRun;
use bloom_hearing_core::PipelineArtifact;
use bloom_hearing_core::RunMetadataArtifact;
use bloom_hearing_core::format_json_pretty;
use bloom_hearing_core::sha256_file;
use bloom_hearing_opencode::OpencodeError;
use bloom_hearing_opencode::OpencodeRunRequest;
use bloom_hearing_opencode::resolve_reasoning_variant;
use bloom_hearing_opencode::run_prompt;
use bloom_hearing_opencode::run_prompt_with_continuation;
use bloom_hearing_prompts::PromptSet;
use bloom_hearing_prompts::render_template;
use clap::Parser;
use serde::Serialize;
use serde_json::Value;

use selection::select_source;

pub const COMMAND_NAME: &str = "qa";

const QA_MAX_REPAIR_RETRIES: usize = 5;
// Initial attempt plus the bounded repair retries above.
const QA_MAX_TOTAL_ATTEMPTS: usize = QA_MAX_REPAIR_RETRIES + 1;
const QA_RESPONSE_SCHEMA_EXAMPLE: &str = "{\"answer\":\"<string>\",\"confidence\":\"<string>\"}";

#[derive(Parser, Debug)]
struct Cli {
    #[arg(long)]
    input: String,

    #[arg(long)]
    question: String,

    #[arg(long)]
    resolution: Option<String>,

    #[arg(long, default_value = "auto")]
    source: String,

    #[arg(long, default_value = "answer")]
    format: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct QaResult {
    pub answer: String,
    pub confidence: String,
    pub source: String,
    pub resolution_tier: String,
    pub resolution_selection_mode: String,
    pub requested_resolution_tier: Option<String>,
    pub selected_resolution_tier: String,
    pub input_fingerprint: String,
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
            return simple_failure(1, &format!("failed to bootstrap qa runtime: {error}\n"));
        }
    };
    if cli.format != "answer" && cli.format != "json" {
        let failure = ContractFailure::usage(
            bloom_hearing_contract::CODE_USAGE_INVALID,
            format!(
                "unsupported format `{}`; expected answer or json",
                cli.format
            ),
        );
        return emit_failure(&run, &cli.format, failure);
    }
    if cli.source != "auto" && cli.source != "review" && cli.source != "artifacts" {
        let failure = ContractFailure::usage(
            bloom_hearing_contract::CODE_USAGE_INVALID,
            format!(
                "unsupported source `{}`; expected auto, review, or artifacts",
                cli.source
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
    let selection = match select_source(
        &loaded.paths.cache_dir,
        &loaded.paths.runs_dir,
        &input_fingerprint,
        cli.resolution.as_deref(),
        &cli.source,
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
        &prompt_set.qa,
        &[
            ("input_fingerprint", selection.input_fingerprint.clone()),
            (
                "resolution_tier",
                selection.selected_tier.as_str().to_string(),
            ),
            ("source_kind", selection.source_kind.clone()),
            ("question", cli.question.clone()),
            ("artifact_text", selection.artifact_text.clone()),
        ],
    );
    let variant = resolve_reasoning_variant(&loaded.raw.lrm.qa_reasoning_target);
    let retry_count = loaded.raw.lrm.opencode_retry_count_usize();
    let parsed_answer = match run_qa_prompt_with_retries(&OpencodeRunRequest {
        command_path: commands.opencode_command.clone(),
        model: loaded.raw.lrm.qa_model.clone(),
        prompt,
        variant,
        retry_count,
    }) {
        Ok(parsed_answer) => parsed_answer,
        Err(error) => {
            let failure = lrm_execution_failure(error);
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let qa_text_path = run.run_dir.join("qa.txt");
    if let Err(error) = run.write_text(&qa_text_path, &parsed_answer.answer) {
        let failure = ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string());
        return emit_failure(&run, &cli.format, failure);
    }
    let run_metadata = RunMetadataArtifact {
        command: COMMAND_NAME.to_string(),
        run_id: run.meta.run_id.clone(),
        timestamp_unix: run.meta.timestamp_unix,
        input_fingerprint: selection.input_fingerprint.clone(),
        resolution_tier: selection.selected_tier.as_str().to_string(),
        asr_model: selection.asr_model.clone(),
    };
    if let Err(error) = run.write_json(&run.meta_path, &run_metadata) {
        let failure = ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string());
        return emit_failure(&run, &cli.format, failure);
    }
    let result = QaResult {
        answer: parsed_answer.answer.clone(),
        confidence: parsed_answer.confidence.clone(),
        source: selection.source_kind.clone(),
        resolution_tier: selection.selected_tier.as_str().to_string(),
        resolution_selection_mode: selection.selection_mode.as_str().to_string(),
        requested_resolution_tier: cli.resolution.clone(),
        selected_resolution_tier: selection.selected_tier.as_str().to_string(),
        input_fingerprint: selection.input_fingerprint.clone(),
    };
    let mut artifacts = BTreeMap::new();
    artifacts.insert(
        "qa_text".to_string(),
        qa_text_path.to_string_lossy().to_string(),
    );
    let pipeline = PipelineArtifact {
        meta: ArtifactMeta::new(
            run.meta.run_id.clone(),
            run.meta.timestamp_unix,
            selection.input_fingerprint.clone(),
            selection.selected_tier.as_str().to_string(),
            selection.asr_model.clone(),
        ),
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
    emit_success(&cli.format, &envelope)
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ParsedAnswer {
    answer: String,
    confidence: String,
}

fn run_qa_prompt_with_retries(request: &OpencodeRunRequest) -> anyhow::Result<ParsedAnswer> {
    let mut run_attempt = |prompt: &str, continue_session: bool| -> anyhow::Result<String> {
        let mut attempt_request = request.clone();
        attempt_request.prompt = prompt.to_string();
        let response = if continue_session {
            run_prompt_with_continuation(&attempt_request, true)?
        } else {
            run_prompt(&attempt_request)?
        };
        Ok(response.text)
    };
    retry_qa_answer(&request.prompt, &mut run_attempt)
}

fn retry_qa_answer<F>(initial_prompt: &str, run_attempt: &mut F) -> anyhow::Result<ParsedAnswer>
where
    F: FnMut(&str, bool) -> anyhow::Result<String>,
{
    let first_response = run_attempt(initial_prompt, false)?;
    match parse_answer_json(&first_response) {
        Ok(answer) => Ok(answer),
        Err(error) => {
            let mut last_validation_error = error.to_string();
            for _ in 0..QA_MAX_REPAIR_RETRIES {
                let repair_prompt = build_qa_repair_prompt(&last_validation_error);
                let repair_response = run_attempt(&repair_prompt, true)?;
                match parse_answer_json(&repair_response) {
                    Ok(answer) => return Ok(answer),
                    Err(error) => {
                        last_validation_error = error.to_string();
                    }
                }
            }
            anyhow::bail!(
                "qa response remained invalid after {} attempts ({} retries); final validation error: {}; expected compact JSON object exactly like {} with no extra keys or wrapper text",
                QA_MAX_TOTAL_ATTEMPTS,
                QA_MAX_REPAIR_RETRIES,
                last_validation_error,
                QA_RESPONSE_SCHEMA_EXAMPLE
            )
        }
    }
}

fn build_qa_repair_prompt(validation_error: &str) -> String {
    format!(
        "Your previous reply did not satisfy the QA JSON output contract.\nExact validation error: {validation_error}\n\nReply again in the same continuation and output exactly one compact JSON object only:\n{QA_RESPONSE_SCHEMA_EXAMPLE}\n\nRequired contract:\n- The top-level value must be a JSON object\n- It must contain exactly two keys: `answer` and `confidence`\n- `answer` must be a JSON string\n- `confidence` must be a JSON string\n- Do not reply conversationally\n- Do not add markdown, code fences, wrappers, explanations, or extra keys\n- Do not output any text before or after the JSON object"
    )
}

fn parse_answer_json(raw_text: &str) -> anyhow::Result<ParsedAnswer> {
    let parsed: Value = serde_json::from_str(raw_text.trim())?;
    let object = parsed
        .as_object()
        .ok_or_else(|| anyhow::anyhow!("qa response must be a JSON object"))?;
    for key in object.keys() {
        if key != "answer" && key != "confidence" {
            anyhow::bail!("qa response contains unexpected field `{key}`");
        }
    }
    let answer = object
        .get("answer")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("qa response missing string field `answer`"))?;
    let confidence = object
        .get("confidence")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("qa response missing string field `confidence`"))?;
    Ok(ParsedAnswer {
        answer: answer.to_string(),
        confidence: confidence.to_string(),
    })
}

fn lrm_execution_failure(error: anyhow::Error) -> ContractFailure {
    if let Some(opencode_error) = error.downcast_ref::<OpencodeError>() {
        return ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, opencode_error.message.clone())
            .with_detail("opencode", opencode_error.diagnostics_value());
    }
    ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string())
}

fn emit_success(format: &str, envelope: &SuccessEnvelope<QaResult>) -> CommandOutput {
    if format == "json" {
        let stdout = match format_json_pretty(envelope) {
            Ok(stdout) => format!("{stdout}\n"),
            Err(error) => {
                return simple_failure(1, &format!("failed to serialize qa json: {error}\n"));
            }
        };
        return CommandOutput::success(stdout);
    }
    CommandOutput::success(format!("{}\n", envelope.result.answer))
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
                return simple_failure(1, &format!("failed to serialize qa error json: {error}\n"));
            }
        };
        return CommandOutput::failure(failure.exit_code, stdout, String::new());
    }
    let stderr = format!(
        "qa failed [{}]: {}\n",
        envelope.error.code, envelope.error.message
    );
    CommandOutput::failure(failure.exit_code, String::new(), stderr)
}

fn simple_failure(exit_code: i32, stderr: &str) -> CommandOutput {
    CommandOutput::failure(exit_code, String::new(), stderr.to_string())
}

#[cfg(test)]
mod tests;
