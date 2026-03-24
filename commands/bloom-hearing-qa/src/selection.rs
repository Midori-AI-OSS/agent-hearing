use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;

use bloom_hearing_contract::CODE_INPUT_INVALID;
use bloom_hearing_contract::CODE_RESOLUTION_ARTIFACT_MISMATCH;
use bloom_hearing_contract::CODE_RESOLUTION_INVALID;
use bloom_hearing_contract::CODE_RESOLUTION_SOURCE_MISSING;
use bloom_hearing_contract::ContractFailure;
use bloom_hearing_contract::SelectionMode;
use bloom_hearing_contract::WarningEntry;
use bloom_hearing_core::candidate_cmp;
use bloom_hearing_core::extraction_text;
use bloom_hearing_core::load_extraction_artifact;
use bloom_hearing_core::load_review_artifact;
use bloom_hearing_core::scan_extraction_artifacts;
use bloom_hearing_core::scan_review_artifacts;
use serde_json::Value;
use serde_json::json;

use crate::COMMAND_NAME;

#[derive(Clone, Debug)]
pub(crate) struct SelectedSource {
    pub(crate) source_kind: String,
    pub(crate) selected_tier: bloom_hearing_contract::ResolutionTier,
    pub(crate) input_fingerprint: String,
    pub(crate) asr_model: String,
    pub(crate) artifact_text: String,
    pub(crate) selection_mode: SelectionMode,
    pub(crate) warnings: Vec<WarningEntry>,
}

pub(crate) fn select_source(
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
