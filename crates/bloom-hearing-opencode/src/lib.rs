use std::process::Command;

use anyhow::Context;
use anyhow::Result;
use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpencodeRunRequest {
    pub command_path: String,
    pub provider: String,
    pub model: String,
    pub prompt: String,
    pub variant: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OpencodeRunResponse {
    pub text: String,
    pub variant_used: String,
}

pub fn resolve_reasoning_variant(
    command_path: &str,
    provider: &str,
    model: &str,
    allow_xhigh_if_supported: bool,
) -> String {
    if allow_xhigh_if_supported
        && model_supports_xhigh(command_path, provider, model).unwrap_or(false)
    {
        return "xhigh".to_string();
    }
    "high".to_string()
}

pub fn model_supports_xhigh(command_path: &str, provider: &str, model: &str) -> Result<bool> {
    let output = Command::new(command_path)
        .args(["models", provider, "--verbose"])
        .output()
        .with_context(|| {
            format!("failed to execute `{command_path} models {provider} --verbose`")
        })?;
    if !output.status.success() {
        anyhow::bail!(
            "opencode models command failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )
    }
    let stdout =
        String::from_utf8(output.stdout).context("opencode models stdout was not valid utf-8")?;
    let requested_id = model.split('/').next_back().unwrap_or(model);
    for object in parse_json_objects(&stdout) {
        let value: Value =
            serde_json::from_str(&object).context("failed to parse opencode models object")?;
        let model_id = value.get("id").and_then(Value::as_str).unwrap_or_default();
        if model_id != requested_id {
            continue;
        }
        let supports = value
            .get("variants")
            .and_then(Value::as_object)
            .map(|variants| variants.contains_key("xhigh"))
            .unwrap_or(false);
        return Ok(supports);
    }
    Ok(false)
}

pub fn run_prompt(request: &OpencodeRunRequest) -> Result<OpencodeRunResponse> {
    run_prompt_with_continuation(request, false)
}

pub fn run_prompt_with_continuation(
    request: &OpencodeRunRequest,
    continue_session: bool,
) -> Result<OpencodeRunResponse> {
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
        variant_used: request.variant.clone(),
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
    arguments.push("--variant".to_string());
    arguments.push(request.variant.clone());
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

fn parse_json_objects(raw_output: &str) -> Vec<String> {
    let mut objects = Vec::new();
    let mut depth = 0_i32;
    let mut start_index = None;
    let mut in_string = false;
    let mut escaped = false;
    for (index, character) in raw_output.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
                continue;
            }
            if character == '\\' {
                escaped = true;
                continue;
            }
            if character == '"' {
                in_string = false;
            }
            continue;
        }
        if character == '"' {
            in_string = true;
            continue;
        }
        if character == '{' {
            if depth == 0 {
                start_index = Some(index);
            }
            depth += 1;
            continue;
        }
        if character == '}' {
            depth -= 1;
            if depth == 0 {
                if let Some(start) = start_index {
                    objects.push(raw_output[start..=index].to_string());
                }
                start_index = None;
            }
        }
    }
    objects
}

#[cfg(test)]
mod tests {
    use super::OpencodeRunRequest;
    use super::build_run_arguments;
    use super::extract_text_response;
    use super::parse_json_objects;

    #[test]
    fn parses_model_objects_from_verbose_output() {
        let output = "openai/gpt-5.4\n{\n  \"id\": \"gpt-5.4\",\n  \"variants\": {\n    \"high\": {},\n    \"xhigh\": {}\n  }\n}\nopenai/gpt-5-codex\n{\n  \"id\": \"gpt-5-codex\",\n  \"variants\": {\n    \"high\": {}\n  }\n}\n";
        let objects = parse_json_objects(output);
        assert_eq!(objects.len(), 2);
        assert!(objects[0].contains("gpt-5.4"));
        assert!(objects[1].contains("gpt-5-codex"));
    }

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
            provider: "github-copilot".to_string(),
            model: "github-copilot/gpt-5.4-mini".to_string(),
            prompt: "Return JSON".to_string(),
            variant: "high".to_string(),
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
            provider: "github-copilot".to_string(),
            model: "github-copilot/gpt-5.4-mini".to_string(),
            prompt: "Repair the JSON".to_string(),
            variant: "xhigh".to_string(),
        };
        let arguments = build_run_arguments(&request, true);
        assert_eq!(arguments[0], "run");
        assert_eq!(arguments[1], "-c");
        assert_eq!(arguments[2], "--format");
        assert_eq!(arguments.last().expect("prompt arg"), "Repair the JSON");
    }
}
