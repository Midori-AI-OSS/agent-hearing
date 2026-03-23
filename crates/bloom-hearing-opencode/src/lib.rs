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
    let output = Command::new(&request.command_path)
        .args([
            "run",
            "--format",
            "json",
            "--model",
            &request.model,
            "--variant",
            &request.variant,
            &request.prompt,
        ])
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
    let text = extract_text_response(&stdout)?;
    Ok(OpencodeRunResponse {
        text,
        variant_used: request.variant.clone(),
    })
}

pub fn extract_text_response(stdout: &str) -> Result<String> {
    let mut collected = Vec::new();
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
        anyhow::bail!("opencode run returned no text events")
    }
    Ok(collected.join("\n"))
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
        let text = extract_text_response(stdout).expect("extract text");
        assert_eq!(text, "Hello\nWorld");
    }
}
