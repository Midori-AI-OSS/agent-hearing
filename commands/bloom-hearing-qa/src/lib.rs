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
use bloom_hearing_core::ManagedRun;
use bloom_hearing_core::PipelineArtifact;
use bloom_hearing_core::RunMetadataArtifact;
use bloom_hearing_core::candidate_cmp;
use bloom_hearing_core::extraction_text;
use bloom_hearing_core::format_json_pretty;
use bloom_hearing_core::load_extraction_artifact;
use bloom_hearing_core::load_review_artifact;
use bloom_hearing_core::scan_extraction_artifacts;
use bloom_hearing_core::scan_review_artifacts;
use bloom_hearing_core::sha256_file;
use bloom_hearing_opencode::OpencodeRunRequest;
use bloom_hearing_opencode::resolve_reasoning_variant;
use bloom_hearing_opencode::run_prompt;
use bloom_hearing_prompts::PromptSet;
use bloom_hearing_prompts::render_template;
use clap::Parser;
use serde::Serialize;
use serde_json::Value;
use serde_json::json;

pub const COMMAND_NAME: &str = "qa";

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

#[derive(Clone, Debug)]
struct SelectedSource {
    source_kind: String,
    selected_tier: bloom_hearing_contract::ResolutionTier,
    input_fingerprint: String,
    asr_model: String,
    artifact_text: String,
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
    let variant = resolve_reasoning_variant(
        &commands.opencode_command,
        &loaded.raw.lrm.provider,
        &loaded.raw.lrm.qa_model,
        loaded.raw.lrm.allow_xhigh_if_supported,
    );
    let response = match run_prompt(&OpencodeRunRequest {
        command_path: commands.opencode_command.clone(),
        provider: loaded.raw.lrm.provider.clone(),
        model: loaded.raw.lrm.qa_model.clone(),
        prompt,
        variant,
    }) {
        Ok(response) => response,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string());
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let parsed_answer = match parse_answer_json(&response.text) {
        Ok(answer) => answer,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_LRM_EXECUTION_FAILED, error.to_string());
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

#[derive(Clone, Debug)]
struct ParsedAnswer {
    answer: String,
    confidence: String,
}

fn parse_answer_json(raw_text: &str) -> anyhow::Result<ParsedAnswer> {
    let parsed: Value = serde_json::from_str(raw_text.trim())?;
    let answer = parsed
        .get("answer")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("qa response missing string field `answer`"))?;
    let confidence = parsed
        .get("confidence")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow::anyhow!("qa response missing string field `confidence`"))?;
    Ok(ParsedAnswer {
        answer: answer.to_string(),
        confidence: confidence.to_string(),
    })
}

fn select_source(
    cache_dir: &Path,
    runs_dir: &Path,
    input_fingerprint: &str,
    requested_resolution: Option<&str>,
    source_policy: &str,
) -> Result<SelectedSource, ContractFailure> {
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
    let mut reviews = scan_review_artifacts(runs_dir)
        .map_err(|error| ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string()))?;
    let mut extractions = scan_extraction_artifacts(cache_dir)
        .map_err(|error| ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string()))?;
    reviews.retain(|candidate| candidate.input_fingerprint.as_deref() == Some(input_fingerprint));
    extractions
        .retain(|candidate| candidate.input_fingerprint.as_deref() == Some(input_fingerprint));

    match (requested_tier, source_policy) {
        (Some(tier), "auto") => {
            select_explicit_auto(input_fingerprint, tier, &reviews, &extractions)
        }
        (Some(tier), "review") => {
            select_explicit_review(input_fingerprint, tier, &reviews, &extractions)
        }
        (Some(tier), "artifacts") => {
            select_explicit_artifacts(input_fingerprint, tier, &extractions)
        }
        (None, "auto") => select_implicit_auto(input_fingerprint, &reviews, &extractions),
        (None, "review") => select_implicit_review(input_fingerprint, &reviews, &extractions),
        (None, "artifacts") => select_implicit_artifacts(input_fingerprint, &extractions),
        _ => Err(ContractFailure::usage(
            bloom_hearing_contract::CODE_USAGE_INVALID,
            "unsupported qa source selection state",
        )),
    }
}

fn select_explicit_auto(
    input_fingerprint: &str,
    tier: bloom_hearing_contract::ResolutionTier,
    reviews: &[bloom_hearing_core::ScannedArtifact],
    extractions: &[bloom_hearing_core::ScannedArtifact],
) -> Result<SelectedSource, ContractFailure> {
    if let Some(review_candidate) = pick_same_tier_candidate(reviews, tier) {
        return build_review_source(
            review_candidate.path,
            input_fingerprint,
            tier,
            SelectionMode::Explicit,
            Vec::new(),
            Some(tier),
        );
    }
    if let Some(extraction_candidate) = pick_same_tier_candidate(extractions, tier) {
        return build_artifact_source(
            extraction_candidate.path,
            input_fingerprint,
            tier,
            SelectionMode::Explicit,
            Vec::new(),
            Some(tier),
        );
    }
    if let Some(cross_tier) = find_cross_tier_candidate(reviews, extractions) {
        return Err(mismatch_failure(
            Some(tier),
            tier,
            cross_tier.resolution_tier_raw.as_deref(),
            Some(&cross_tier.path),
        ));
    }
    Err(source_missing_failure(Some(tier), input_fingerprint))
}

fn select_explicit_review(
    input_fingerprint: &str,
    tier: bloom_hearing_contract::ResolutionTier,
    reviews: &[bloom_hearing_core::ScannedArtifact],
    extractions: &[bloom_hearing_core::ScannedArtifact],
) -> Result<SelectedSource, ContractFailure> {
    let Some(review_candidate) = pick_same_tier_candidate(reviews, tier) else {
        if let Some(cross_tier) = find_cross_tier_candidate(reviews, &[]) {
            return Err(mismatch_failure(
                Some(tier),
                tier,
                cross_tier.resolution_tier_raw.as_deref(),
                Some(&cross_tier.path),
            ));
        }
        return Err(source_missing_failure(Some(tier), input_fingerprint));
    };
    if pick_same_tier_candidate(extractions, tier).is_none() {
        return Err(source_missing_failure(Some(tier), input_fingerprint));
    }
    build_review_source(
        review_candidate.path,
        input_fingerprint,
        tier,
        SelectionMode::Explicit,
        Vec::new(),
        Some(tier),
    )
}

fn select_explicit_artifacts(
    input_fingerprint: &str,
    tier: bloom_hearing_contract::ResolutionTier,
    extractions: &[bloom_hearing_core::ScannedArtifact],
) -> Result<SelectedSource, ContractFailure> {
    let Some(extraction_candidate) = pick_same_tier_candidate(extractions, tier) else {
        if let Some(cross_tier) = find_cross_tier_candidate(&[], extractions) {
            return Err(mismatch_failure(
                Some(tier),
                tier,
                cross_tier.resolution_tier_raw.as_deref(),
                Some(&cross_tier.path),
            ));
        }
        return Err(source_missing_failure(Some(tier), input_fingerprint));
    };
    build_artifact_source(
        extraction_candidate.path,
        input_fingerprint,
        tier,
        SelectionMode::Explicit,
        Vec::new(),
        Some(tier),
    )
}

fn select_implicit_auto(
    input_fingerprint: &str,
    reviews: &[bloom_hearing_core::ScannedArtifact],
    extractions: &[bloom_hearing_core::ScannedArtifact],
) -> Result<SelectedSource, ContractFailure> {
    for tier in bloom_hearing_contract::ResolutionTier::ORDER_DESC {
        if let Some(review_candidate) = pick_same_tier_candidate(reviews, tier) {
            let warning = implicit_warning(COMMAND_NAME, input_fingerprint, tier, "review");
            return build_review_source(
                review_candidate.path,
                input_fingerprint,
                tier,
                SelectionMode::Implicit,
                vec![warning],
                None,
            );
        }
        if let Some(extraction_candidate) = pick_same_tier_candidate(extractions, tier) {
            let warning = implicit_warning(COMMAND_NAME, input_fingerprint, tier, "artifacts");
            return build_artifact_source(
                extraction_candidate.path,
                input_fingerprint,
                tier,
                SelectionMode::Implicit,
                vec![warning],
                None,
            );
        }
    }
    Err(source_missing_failure(None, input_fingerprint))
}

fn select_implicit_review(
    input_fingerprint: &str,
    reviews: &[bloom_hearing_core::ScannedArtifact],
    extractions: &[bloom_hearing_core::ScannedArtifact],
) -> Result<SelectedSource, ContractFailure> {
    for tier in bloom_hearing_contract::ResolutionTier::ORDER_DESC {
        if let Some(review_candidate) = pick_same_tier_candidate(reviews, tier) {
            if pick_same_tier_candidate(extractions, tier).is_none() {
                continue;
            }
            let warning = implicit_warning(COMMAND_NAME, input_fingerprint, tier, "review");
            return build_review_source(
                review_candidate.path,
                input_fingerprint,
                tier,
                SelectionMode::Implicit,
                vec![warning],
                None,
            );
        }
    }
    Err(source_missing_failure(None, input_fingerprint))
}

fn select_implicit_artifacts(
    input_fingerprint: &str,
    extractions: &[bloom_hearing_core::ScannedArtifact],
) -> Result<SelectedSource, ContractFailure> {
    for tier in bloom_hearing_contract::ResolutionTier::ORDER_DESC {
        if let Some(extraction_candidate) = pick_same_tier_candidate(extractions, tier) {
            let warning = implicit_warning(COMMAND_NAME, input_fingerprint, tier, "artifacts");
            return build_artifact_source(
                extraction_candidate.path,
                input_fingerprint,
                tier,
                SelectionMode::Implicit,
                vec![warning],
                None,
            );
        }
    }
    Err(source_missing_failure(None, input_fingerprint))
}

fn pick_same_tier_candidate(
    candidates: &[bloom_hearing_core::ScannedArtifact],
    tier: bloom_hearing_contract::ResolutionTier,
) -> Option<bloom_hearing_core::ScannedArtifact> {
    let mut same_tier = candidates
        .iter()
        .filter(|candidate| candidate.usable && candidate.resolution_tier == Some(tier))
        .cloned()
        .collect::<Vec<_>>();
    same_tier.sort_by(candidate_cmp);
    same_tier.into_iter().next()
}

fn find_cross_tier_candidate<'a>(
    reviews: &'a [bloom_hearing_core::ScannedArtifact],
    extractions: &'a [bloom_hearing_core::ScannedArtifact],
) -> Option<&'a bloom_hearing_core::ScannedArtifact> {
    reviews
        .iter()
        .chain(extractions.iter())
        .find(|candidate| candidate.resolution_tier_raw.is_some())
}

fn build_review_source(
    review_path: PathBuf,
    input_fingerprint: &str,
    selected_tier: bloom_hearing_contract::ResolutionTier,
    selection_mode: SelectionMode,
    warnings: Vec<WarningEntry>,
    requested_tier: Option<bloom_hearing_contract::ResolutionTier>,
) -> Result<SelectedSource, ContractFailure> {
    let review = load_review_artifact(&review_path).map_err(|error| {
        ContractFailure::runtime(CODE_RESOLUTION_ARTIFACT_MISMATCH, error.to_string())
    })?;
    if review.meta.input_fingerprint != input_fingerprint {
        return Err(mismatch_failure(
            requested_tier,
            selected_tier,
            Some(&review.meta.resolution_tier),
            Some(&review_path),
        ));
    }
    let review_tier = review
        .meta
        .resolution_tier
        .parse::<bloom_hearing_contract::ResolutionTier>()
        .map_err(|_| {
            mismatch_failure(
                requested_tier,
                selected_tier,
                Some(&review.meta.resolution_tier),
                Some(&review_path),
            )
        })?;
    if review_tier != selected_tier {
        return Err(mismatch_failure(
            requested_tier,
            selected_tier,
            Some(&review.meta.resolution_tier),
            Some(&review_path),
        ));
    }
    let extraction_path = PathBuf::from(&review.source_extraction_json);
    let extraction = load_extraction_artifact(&extraction_path).map_err(|error| {
        ContractFailure::runtime(CODE_RESOLUTION_SOURCE_MISSING, error.to_string())
    })?;
    if extraction.meta.input_fingerprint != input_fingerprint {
        return Err(mismatch_failure(
            requested_tier,
            selected_tier,
            Some(&extraction.meta.resolution_tier),
            Some(&extraction_path),
        ));
    }
    let extraction_tier = extraction
        .meta
        .resolution_tier
        .parse::<bloom_hearing_contract::ResolutionTier>()
        .map_err(|_| {
            mismatch_failure(
                requested_tier,
                selected_tier,
                Some(&extraction.meta.resolution_tier),
                Some(&extraction_path),
            )
        })?;
    if extraction_tier != selected_tier {
        return Err(mismatch_failure(
            requested_tier,
            selected_tier,
            Some(&extraction.meta.resolution_tier),
            Some(&extraction_path),
        ));
    }
    Ok(SelectedSource {
        source_kind: "review".to_string(),
        selected_tier,
        input_fingerprint: input_fingerprint.to_string(),
        asr_model: extraction.meta.asr_model.clone(),
        artifact_text: review.cleaned_markdown,
        selection_mode,
        warnings,
    })
}

fn build_artifact_source(
    extraction_path: PathBuf,
    input_fingerprint: &str,
    selected_tier: bloom_hearing_contract::ResolutionTier,
    selection_mode: SelectionMode,
    warnings: Vec<WarningEntry>,
    requested_tier: Option<bloom_hearing_contract::ResolutionTier>,
) -> Result<SelectedSource, ContractFailure> {
    let extraction = load_extraction_artifact(&extraction_path).map_err(|error| {
        ContractFailure::runtime(CODE_RESOLUTION_ARTIFACT_MISMATCH, error.to_string())
    })?;
    if extraction.meta.input_fingerprint != input_fingerprint {
        return Err(mismatch_failure(
            requested_tier,
            selected_tier,
            Some(&extraction.meta.resolution_tier),
            Some(&extraction_path),
        ));
    }
    let extraction_tier = extraction
        .meta
        .resolution_tier
        .parse::<bloom_hearing_contract::ResolutionTier>()
        .map_err(|_| {
            mismatch_failure(
                requested_tier,
                selected_tier,
                Some(&extraction.meta.resolution_tier),
                Some(&extraction_path),
            )
        })?;
    if extraction_tier != selected_tier {
        return Err(mismatch_failure(
            requested_tier,
            selected_tier,
            Some(&extraction.meta.resolution_tier),
            Some(&extraction_path),
        ));
    }
    let artifact_text = extraction_text(&extraction);
    Ok(SelectedSource {
        source_kind: "artifacts".to_string(),
        selected_tier,
        input_fingerprint: input_fingerprint.to_string(),
        asr_model: extraction.meta.asr_model.clone(),
        artifact_text,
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
            Some(tier) => format!("No source found for resolution tier `{}`. {}", tier.as_str(), tier.rerun_hint()),
            None => "No eligible review or extraction source found. Rerun `transcribe --resolution <tier>` for this input.".to_string(),
        },
    );
    failure
        .error
        .details
        .insert("input_fingerprint".to_string(), json!(input_fingerprint));
    failure.error.details.insert(
        "requested_resolution_tier".to_string(),
        requested_tier
            .map(|tier| json!(tier.as_str()))
            .unwrap_or(Value::Null),
    );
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
        "Located source artifact metadata did not match the selected resolution tier.",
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
