use std::process::Command;

use anyhow::Context;
use anyhow::Result;
use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpencodeRunRequest {
    pub command_path: String,
    pub model: String,
    pub prompt: String,
    pub variant: Option<String>,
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
    match run_prompt_once(request, continue_session) {
        Ok(response) => Ok(response),
        Err(primary_error) => {
            if request.variant.is_none() {
                return Err(primary_error);
            }
            let mut fallback_request = request.clone();
            fallback_request.variant = None;
            match run_prompt_once(&fallback_request, continue_session) {
                Ok(response) => Ok(response),
                Err(fallback_error) => anyhow::bail!(
                    "opencode run failed with configured variant, and provider-default retry failed; primary: {}; fallback: {}",
                    primary_error,
                    fallback_error
                ),
            }
        }
    }
}

fn run_prompt_once(request: &OpencodeRunRequest, continue_session: bool) -> Result<OpencodeRunResponse> {
    let arguments = build_run_arguments(request, continue_session);
    let output = Command::new(&request.command_path)
        .args(&arguments)
        .output()
        .with_context(|| format!("failed to execute `{}`", request.command_path))?;
    if !output.status.success() {
        anyhow::bail!(
            "opencode run failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
    }
    let stdout =
        String::from_utf8(output.stdout).context("opencode run stdout was not valid utf-8")?;
    let stderr =
        String::from_utf8(output.stderr).context("opencode run stderr was not valid utf-8")?;
    let text = extract_text_response(&stdout, &stderr)?;
    Ok(OpencodeRunResponse {
        text,
        variant_used: request
            .variant
            .clone()
            .unwrap_or_else(|| "provider-default".to_string()),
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
    let mut collected = Vec::new();
    let mut errors = Vec::new();
    for line in stdout.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let event: Value = serde_json::from_str(line)
            .with_context(|| format!("failed to parse opencode event line: {line}"))?;
        let event_type = event
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if event_type == "error" {
            if let Some(message) = extract_error_message(&event) {
                errors.push(message);
            } else {
                errors.push(line.trim().to_string());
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
        let stderr_summary = stderr.trim();
        if !errors.is_empty() && !stderr_summary.is_empty() {
            anyhow::bail!(
                "opencode run returned error event: {}; stderr: {}",
                errors.join(" | "),
                stderr_summary
            )
        }
        if !errors.is_empty() {
            anyhow::bail!("opencode run returned error event: {}", errors.join(" | "))
        }
        if !stderr_summary.is_empty() {
            anyhow::bail!(
                "opencode run returned no text events; stderr: {}",
                stderr_summary
            )
        }
        anyhow::bail!("opencode run returned no text events")
    }
    Ok(collected.join("\n"))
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

#[cfg(test)]
mod tests {
    use super::OpencodeRunRequest;
    use super::build_run_arguments;
    use super::extract_text_response;
    use super::resolve_reasoning_variant;

    #[test]
    fn extracts_text_events_only() {
        let stdout = "{\"type\":\"step_start\"}\n{\"type\":\"text\",\"part\":{\"text\":\"Hello\"}}\n{\"type\":\"text\",\"part\":{\"text\":\"World\"}}\n";
        let text = extract_text_response(stdout, "").expect("extract text");
        assert_eq!(text, "Hello\nWorld");
    }

    #[test]
    fn reports_error_event_details_when_no_text_is_returned() {
        let stdout = "{\"type\":\"error\",\"error\":{\"name\":\"UnknownError\",\"data\":{\"message\":\"Model not found: openai/gpt-oss-20b.\"}}}\n";
        let error = extract_text_response(
            stdout,
            "ProviderModelNotFoundError: ProviderModelNotFoundError",
        )
        .expect_err("expected error");
        assert_eq!(
            error.to_string(),
            "opencode run returned error event: UnknownError: Model not found: openai/gpt-oss-20b.; stderr: ProviderModelNotFoundError: ProviderModelNotFoundError"
        );
    }

    #[test]
    fn build_run_arguments_match_legacy_invocation_without_continuation() {
        let request = OpencodeRunRequest {
            command_path: "opencode".to_string(),
            model: "github-copilot/gpt-5.4-mini".to_string(),
            prompt: "Return JSON".to_string(),
            variant: Some("high".to_string()),
        };
        let arguments = build_run_arguments(&request, false);
        assert_eq!(
            arguments,
            vec![
                "run".to_string(),
                "--format".to_string(),
                "json".to_string(),
                "--model".to_string(),
                "github-copilot/gpt-5.4-mini".to_string(),
                "--variant".to_string(),
                "high".to_string(),
                "Return JSON".to_string(),
            ]
        );
    }

    #[test]
    fn build_run_arguments_include_continuation_flag_for_repair_runs() {
        let request = OpencodeRunRequest {
            command_path: "opencode".to_string(),
            model: "github-copilot/gpt-5.4-mini".to_string(),
            prompt: "Repair the JSON".to_string(),
            variant: Some("xhigh".to_string()),
        };
        let arguments = build_run_arguments(&request, true);
        assert_eq!(arguments[0], "run");
        assert_eq!(arguments[1], "-c");
        assert_eq!(arguments[2], "--format");
        assert_eq!(arguments.last().expect("prompt arg"), "Repair the JSON");
    }

    #[test]
    fn build_run_arguments_omit_variant_when_provider_default_is_requested() {
        let request = OpencodeRunRequest {
            command_path: "opencode".to_string(),
            model: "github-copilot/gpt-5.4-mini".to_string(),
            prompt: "Use default reasoning".to_string(),
            variant: None,
        };
        let arguments = build_run_arguments(&request, false);
        assert!(!arguments.contains(&"--variant".to_string()));
    }

    #[test]
    fn resolve_reasoning_variant_treats_empty_as_provider_default() {
        assert_eq!(resolve_reasoning_variant(""), None);
        assert_eq!(resolve_reasoning_variant("   "), None);
        assert_eq!(
            resolve_reasoning_variant("xhigh"),
            Some("xhigh".to_string())
        );
    }
}
