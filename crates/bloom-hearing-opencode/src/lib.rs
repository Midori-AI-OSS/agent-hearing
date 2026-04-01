mod error;

use std::process::Command;

use anyhow::Result;
use serde_json::Value;

pub use error::OpencodeError;
pub use error::OpencodeErrorKind;

const DEFAULT_COMMAND_PATH: &str = "opencode";
const DEFAULT_MODEL_NAME: &str = "unknown";
const MAX_ERROR_EVENTS: usize = 4;
const MAX_EVENT_TYPES: usize = 8;
const MAX_SUMMARY_CHARS: usize = 240;
const PROVIDER_DEFAULT_VARIANT: &str = "provider-default";

type BoxedOpencodeError = Box<OpencodeError>;
type InternalResult<T> = std::result::Result<T, BoxedOpencodeError>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpencodeRunRequest {
    pub command_path: String,
    pub model: String,
    pub prompt: String,
    pub variant: Option<String>,
    pub retry_count: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpencodeRunResponse {
    pub text: String,
    pub variant_used: String,
}

pub fn resolve_reasoning_variant(reasoning_target: &str) -> Option<String> {
    let trimmed = reasoning_target.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.to_string())
}

pub fn run_prompt(request: &OpencodeRunRequest) -> Result<OpencodeRunResponse> {
    run_prompt_with_continuation(request, false)
}

pub fn run_prompt_with_continuation(
    request: &OpencodeRunRequest,
    continue_session: bool,
) -> Result<OpencodeRunResponse> {
    run_prompt_with_continuation_typed(request, continue_session)
        .map_err(|error| anyhow::Error::new(*error))
}

fn run_prompt_with_continuation_typed(
    request: &OpencodeRunRequest,
    continue_session: bool,
) -> InternalResult<OpencodeRunResponse> {
    let max_attempts = request.retry_count.saturating_add(1);
    let mut last_error = None;
    for attempt_number in 1..=max_attempts {
        match run_prompt_attempt(request, continue_session, attempt_number) {
            Ok(response) => return Ok(response),
            Err(error) => {
                last_error = Some(error);
            }
        }
    }
    Err(last_error.expect("opencode retry loop should always record a final error"))
}

fn run_prompt_attempt(
    request: &OpencodeRunRequest,
    continue_session: bool,
    attempt_number: usize,
) -> InternalResult<OpencodeRunResponse> {
    match run_prompt_once(request, continue_session, attempt_number) {
        Ok(response) => Ok(response),
        Err(primary_error) => {
            if request.variant.is_none() {
                return Err(primary_error);
            }
            let mut fallback_request = request.clone();
            fallback_request.variant = None;
            match run_prompt_once(&fallback_request, continue_session, attempt_number) {
                Ok(response) => Ok(response),
                Err(fallback_error) => Err(Box::new(configured_variant_fallback_failed(
                    request,
                    continue_session,
                    attempt_number,
                    primary_error,
                    fallback_error,
                ))),
            }
        }
    }
}

fn run_prompt_once(
    request: &OpencodeRunRequest,
    continue_session: bool,
    attempt_number: usize,
) -> InternalResult<OpencodeRunResponse> {
    let context = RunAttemptContext::from_request(request, continue_session, attempt_number);
    let arguments = build_run_arguments(request, continue_session);
    let output = Command::new(&request.command_path)
        .args(&arguments)
        .output()
        .map_err(|error| Box::new(launch_failed(&context, &error)))?;
    if !output.status.success() {
        return Err(Box::new(non_zero_exit(
            &context,
            output.status.code(),
            &String::from_utf8_lossy(&output.stderr),
        )));
    }
    let stdout = String::from_utf8(output.stdout)
        .map_err(|error| Box::new(invalid_utf8(&context, "stdout", &error.to_string())))?;
    let stderr = String::from_utf8(output.stderr)
        .map_err(|error| Box::new(invalid_utf8(&context, "stderr", &error.to_string())))?;
    let text = extract_text_response_with_context(&stdout, &stderr, &context)?;
    Ok(OpencodeRunResponse {
        text,
        variant_used: context.variant,
    })
}

fn build_run_arguments(request: &OpencodeRunRequest, continue_session: bool) -> Vec<String> {
    let mut arguments = vec!["run".to_string()];
    if continue_session {
        arguments.push("-c".to_string());
    }
    arguments.push("--format".to_string());
    arguments.push("json".to_string());
    arguments.push("--model".to_string());
    arguments.push(request.model.clone());
    if let Some(variant) = request.variant.as_ref() {
        arguments.push("--variant".to_string());
        arguments.push(variant.clone());
    }
    arguments.push(request.prompt.clone());
    arguments
}

pub fn extract_text_response(stdout: &str, stderr: &str) -> Result<String> {
    extract_text_response_with_context(stdout, stderr, &RunAttemptContext::for_public_extract())
        .map_err(|error| anyhow::Error::new(*error))
}

fn extract_text_response_with_context(
    stdout: &str,
    stderr: &str,
    context: &RunAttemptContext,
) -> InternalResult<String> {
    let mut collected = Vec::new();
    let mut errors = Vec::new();
    let mut observed_event_types = Vec::new();
    let mut parsed_event_count = 0_i64;
    for (line_index, line) in stdout.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let event: Value = serde_json::from_str(line).map_err(|error| {
            Box::new(event_parse_failed(
                context,
                (line_index + 1) as i64,
                parsed_event_count,
                observed_event_types.clone(),
                &error.to_string(),
            ))
        })?;
        parsed_event_count += 1;
        let event_type = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        push_unique_limited(&mut observed_event_types, event_type, MAX_EVENT_TYPES);
        if event_type == "error" {
            if let Some(message) = extract_error_message(&event) {
                push_limited_summary(&mut errors, &message, MAX_ERROR_EVENTS, context);
            } else {
                push_limited_summary(&mut errors, line, MAX_ERROR_EVENTS, context);
            }
            continue;
        }
        if event_type != "text" {
            continue;
        }
        if let Some(text) = event
            .get("part")
            .and_then(|part| part.get("text"))
            .and_then(Value::as_str)
        {
            collected.push(text.to_string());
        }
    }
    if collected.is_empty() {
        return Err(Box::new(no_text_events(
            context,
            summarize_text_with_context(stderr, context),
            errors,
            observed_event_types,
            parsed_event_count,
        )));
    }
    Ok(collected.join("\n"))
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct RunAttemptContext {
    command_path: String,
    model: String,
    configured_variant: Option<String>,
    variant: String,
    continue_session: bool,
    prompt_redaction: Option<String>,
    attempt_number: usize,
    max_attempts: usize,
}

impl RunAttemptContext {
    fn from_request(
        request: &OpencodeRunRequest,
        continue_session: bool,
        attempt_number: usize,
    ) -> Self {
        Self {
            command_path: request.command_path.clone(),
            model: request.model.clone(),
            configured_variant: request.variant.clone(),
            variant: variant_label(request.variant.as_deref()),
            continue_session,
            prompt_redaction: prompt_redaction(&request.prompt),
            attempt_number,
            max_attempts: request.retry_count.saturating_add(1),
        }
    }

    fn for_public_extract() -> Self {
        Self {
            command_path: DEFAULT_COMMAND_PATH.to_string(),
            model: DEFAULT_MODEL_NAME.to_string(),
            configured_variant: None,
            variant: PROVIDER_DEFAULT_VARIANT.to_string(),
            continue_session: false,
            prompt_redaction: None,
            attempt_number: 1,
            max_attempts: 1,
        }
    }
}

fn variant_label(variant: Option<&str>) -> String {
    variant.unwrap_or(PROVIDER_DEFAULT_VARIANT).to_string()
}

fn configured_variant_fallback_failed(
    request: &OpencodeRunRequest,
    continue_session: bool,
    attempt_number: usize,
    primary_error: BoxedOpencodeError,
    fallback_error: BoxedOpencodeError,
) -> OpencodeError {
    let context = RunAttemptContext::from_request(request, continue_session, attempt_number);
    let mut error = new_error(
        OpencodeErrorKind::ConfiguredVariantFallbackFailed,
        format!(
            "opencode run failed with configured variant, and provider-default retry failed; primary: {}; fallback: {}",
            primary_error, fallback_error
        ),
        &context,
    );
    error.primary = Some(primary_error);
    error.fallback = Some(fallback_error);
    error
}

fn launch_failed(context: &RunAttemptContext, error: &std::io::Error) -> OpencodeError {
    let cause_summary = summarize_text_with_context(&error.to_string(), context)
        .unwrap_or_else(|| "unknown launch error".to_string());
    let mut opencode_error = new_error(
        OpencodeErrorKind::LaunchFailed,
        format!(
            "failed to execute `{}`: {}",
            context.command_path, cause_summary
        ),
        context,
    );
    opencode_error.cause_summary = Some(cause_summary);
    opencode_error
}

fn non_zero_exit(
    context: &RunAttemptContext,
    exit_code: Option<i32>,
    stderr: &str,
) -> OpencodeError {
    let stderr_summary = summarize_text_with_context(stderr, context);
    let message = match (exit_code, stderr_summary.as_deref()) {
        (Some(exit_code), Some(stderr_summary)) => {
            format!("opencode run failed with exit code {exit_code}; stderr: {stderr_summary}")
        }
        (Some(exit_code), None) => format!("opencode run failed with exit code {exit_code}"),
        (None, Some(stderr_summary)) => {
            format!("opencode run failed before returning an exit code; stderr: {stderr_summary}")
        }
        (None, None) => "opencode run failed before returning an exit code".to_string(),
    };
    let mut opencode_error = new_error(OpencodeErrorKind::NonZeroExit, message, context);
    opencode_error.exit_code = exit_code;
    opencode_error.stderr_summary = stderr_summary;
    opencode_error
}

fn invalid_utf8(context: &RunAttemptContext, stream: &str, cause: &str) -> OpencodeError {
    let cause_summary =
        summarize_text_with_context(cause, context).unwrap_or_else(|| "invalid utf-8".to_string());
    let kind = if stream == "stdout" {
        OpencodeErrorKind::StdoutInvalidUtf8
    } else {
        OpencodeErrorKind::StderrInvalidUtf8
    };
    let mut opencode_error = new_error(
        kind,
        format!("opencode run {stream} was not valid utf-8: {cause_summary}"),
        context,
    );
    opencode_error.cause_summary = Some(cause_summary);
    opencode_error.utf8_stream = Some(stream.to_string());
    opencode_error
}

fn event_parse_failed(
    context: &RunAttemptContext,
    event_line_number: i64,
    parsed_event_count: i64,
    observed_event_types: Vec<String>,
    cause: &str,
) -> OpencodeError {
    let cause_summary = summarize_text_with_context(cause, context)
        .unwrap_or_else(|| "failed to parse event".to_string());
    let mut opencode_error = new_error(
        OpencodeErrorKind::EventParseFailed,
        format!("failed to parse opencode event line {event_line_number}: {cause_summary}"),
        context,
    );
    opencode_error.observed_event_types = observed_event_types;
    opencode_error.parsed_event_count = Some(parsed_event_count);
    opencode_error.cause_summary = Some(cause_summary);
    opencode_error.event_line_number = Some(event_line_number);
    opencode_error
}

fn no_text_events(
    context: &RunAttemptContext,
    stderr_summary: Option<String>,
    error_events: Vec<String>,
    observed_event_types: Vec<String>,
    parsed_event_count: i64,
) -> OpencodeError {
    let message = match (error_events.is_empty(), stderr_summary.as_deref()) {
        (false, Some(stderr_summary)) => format!(
            "opencode run returned no text events; error events: {}; stderr: {stderr_summary}",
            error_events.join(" | ")
        ),
        (false, None) => format!(
            "opencode run returned no text events; error events: {}",
            error_events.join(" | ")
        ),
        (true, Some(stderr_summary)) => {
            format!("opencode run returned no text events; stderr: {stderr_summary}")
        }
        (true, None) => "opencode run returned no text events".to_string(),
    };
    let mut opencode_error = new_error(OpencodeErrorKind::NoTextEvents, message, context);
    opencode_error.stderr_summary = stderr_summary;
    opencode_error.error_events = error_events;
    opencode_error.observed_event_types = observed_event_types;
    opencode_error.parsed_event_count = Some(parsed_event_count);
    opencode_error
}

fn new_error(
    kind: OpencodeErrorKind,
    message: String,
    context: &RunAttemptContext,
) -> OpencodeError {
    OpencodeError {
        kind,
        message,
        command_path: context.command_path.clone(),
        model: context.model.clone(),
        configured_variant: context.configured_variant.clone(),
        variant: context.variant.clone(),
        continue_session: context.continue_session,
        attempts: usize_to_i64(context.attempt_number),
        max_attempts: usize_to_i64(context.max_attempts),
        exhausted: context.attempt_number >= context.max_attempts,
        exit_code: None,
        stderr_summary: None,
        error_events: Vec::new(),
        observed_event_types: Vec::new(),
        parsed_event_count: None,
        cause_summary: None,
        event_line_number: None,
        utf8_stream: None,
        primary: None,
        fallback: None,
    }
}

fn push_limited_summary(
    values: &mut Vec<String>,
    value: &str,
    limit: usize,
    context: &RunAttemptContext,
) {
    if values.len() >= limit {
        return;
    }
    if let Some(summary) = summarize_text_with_context(value, context) {
        values.push(summary);
    }
}

fn push_unique_limited(values: &mut Vec<String>, value: &str, limit: usize) {
    if value.is_empty() || values.len() >= limit || values.iter().any(|existing| existing == value)
    {
        return;
    }
    values.push(value.to_string());
}

fn summarize_text_with_context(value: &str, context: &RunAttemptContext) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = normalize_diagnostic_text(trimmed);
    let sanitized = redact_prompt(&normalized, context.prompt_redaction.as_deref());
    if sanitized.is_empty() {
        return None;
    }
    let mut characters = sanitized.chars();
    let summary = characters
        .by_ref()
        .take(MAX_SUMMARY_CHARS)
        .collect::<String>();
    if characters.next().is_none() {
        return Some(summary);
    }
    Some(format!("{summary}..."))
}

fn prompt_redaction(prompt: &str) -> Option<String> {
    let normalized = normalize_diagnostic_text(prompt);
    if normalized.is_empty() {
        return None;
    }
    Some(normalized)
}

fn normalize_diagnostic_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn redact_prompt(value: &str, prompt_redaction: Option<&str>) -> String {
    let Some(prompt_redaction) = prompt_redaction else {
        return value.to_string();
    };
    if prompt_redaction.is_empty() {
        return value.to_string();
    }
    value.replace(prompt_redaction, "[REDACTED_PROMPT]")
}

fn extract_error_message(event: &Value) -> Option<String> {
    let error = event.get("error")?;
    let name = error
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let message = error
        .get("data")
        .and_then(|data| data.get("message"))
        .and_then(Value::as_str)
        .or_else(|| error.get("message").and_then(Value::as_str));
    match (name.is_empty(), message) {
        (false, Some(message)) => Some(format!("{name}: {message}")),
        (true, Some(message)) => Some(message.to_string()),
        (false, None) => Some(name.to_string()),
        (true, None) => serde_json::to_string(error).ok(),
    }
}

fn usize_to_i64(value: usize) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests;
