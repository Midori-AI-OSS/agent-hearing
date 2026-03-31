use std::fs;
use std::path::Path;

use crate::OpencodeError;
use crate::OpencodeErrorKind;
use crate::OpencodeRunRequest;
use crate::build_run_arguments;
use crate::extract_text_response;
use crate::resolve_reasoning_variant;
use crate::run_prompt;
use crate::run_prompt_with_continuation;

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
    let error = error
        .downcast::<OpencodeError>()
        .expect("typed opencode error");
    assert_eq!(error.kind, OpencodeErrorKind::NoTextEvents);
    assert_eq!(
        error.message,
        "opencode run returned no text events; error events: UnknownError: Model not found: openai/gpt-oss-20b.; stderr: ProviderModelNotFoundError: ProviderModelNotFoundError"
    );
    assert_eq!(
        error.error_events,
        vec!["UnknownError: Model not found: openai/gpt-oss-20b.".to_string()]
    );
    assert_eq!(
        error.stderr_summary,
        Some("ProviderModelNotFoundError: ProviderModelNotFoundError".to_string())
    );
    assert_eq!(error.observed_event_types, vec!["error".to_string()]);
    assert_eq!(error.parsed_event_count, Some(1));
}

#[test]
fn run_prompt_reports_launch_failure_as_typed_error() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let missing_path = temp_dir.path().join("missing-opencode");
    let error = run_prompt(&OpencodeRunRequest {
        command_path: missing_path.to_string_lossy().to_string(),
        model: "github-copilot/gpt-5.4-mini".to_string(),
        prompt: "Return JSON".to_string(),
        variant: None,
    })
    .expect_err("expected launch failure");

    let error = error
        .downcast::<OpencodeError>()
        .expect("typed opencode error");
    assert_eq!(error.kind, OpencodeErrorKind::LaunchFailed);
    assert_eq!(
        error.command_path,
        missing_path.to_string_lossy().to_string()
    );
    assert_eq!(error.model, "github-copilot/gpt-5.4-mini");
    assert_eq!(error.configured_variant, None);
    assert_eq!(error.variant, "provider-default");
    assert!(!error.continue_session);
    assert!(error.cause_summary.is_some());
}

#[test]
fn run_prompt_reports_non_zero_exit_as_typed_error() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let script_path = temp_dir.path().join("fake-opencode.sh");
    write_executable_script(
        &script_path,
        "#!/bin/sh\nprintf '%s\n' 'provider blew up' >&2\nexit 23\n",
    );

    let error = run_prompt(&OpencodeRunRequest {
        command_path: script_path.to_string_lossy().to_string(),
        model: "github-copilot/gpt-5.4-mini".to_string(),
        prompt: "Return JSON".to_string(),
        variant: None,
    })
    .expect_err("expected non-zero exit");

    let error = error
        .downcast::<OpencodeError>()
        .expect("typed opencode error");
    assert_eq!(error.kind, OpencodeErrorKind::NonZeroExit);
    assert_eq!(error.exit_code, Some(23));
    assert_eq!(error.stderr_summary, Some("provider blew up".to_string()));
    assert_eq!(error.variant, "provider-default");
}

#[test]
fn dual_failure_preserves_primary_and_fallback_diagnostics() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let script_path = temp_dir.path().join("fake-opencode.sh");
    write_executable_script(
        &script_path,
        r#"#!/bin/sh
has_variant=0
for argument in "$@"; do
  if [ "$argument" = "--variant" ]; then
    has_variant=1
  fi
done
if [ "$has_variant" -eq 1 ]; then
  printf '%s\n' '{"type":"error","error":{"name":"UnknownError","data":{"message":"configured variant failed"}}}'
  exit 0
fi
printf '%s\n' 'fallback stderr' >&2
exit 23
"#,
    );

    let error = run_prompt_with_continuation(
        &OpencodeRunRequest {
            command_path: script_path.to_string_lossy().to_string(),
            model: "github-copilot/gpt-5.4-mini".to_string(),
            prompt: "Repair the JSON".to_string(),
            variant: Some("high".to_string()),
        },
        true,
    )
    .expect_err("expected dual failure");

    let error = error
        .downcast::<OpencodeError>()
        .expect("typed opencode error");
    assert_eq!(
        error.kind,
        OpencodeErrorKind::ConfiguredVariantFallbackFailed
    );
    assert_eq!(error.configured_variant, Some("high".to_string()));
    assert_eq!(error.variant, "high");
    assert!(error.continue_session);

    let primary = error.primary.expect("primary error");
    assert_eq!(primary.kind, OpencodeErrorKind::NoTextEvents);
    assert_eq!(primary.variant, "high");
    assert!(primary.continue_session);
    assert_eq!(
        primary.error_events,
        vec!["UnknownError: configured variant failed".to_string()]
    );

    let fallback = error.fallback.expect("fallback error");
    assert_eq!(fallback.kind, OpencodeErrorKind::NonZeroExit);
    assert_eq!(fallback.variant, "provider-default");
    assert!(fallback.continue_session);
    assert_eq!(fallback.exit_code, Some(23));
    assert_eq!(fallback.stderr_summary, Some("fallback stderr".to_string()));
}

#[test]
fn launch_failure_redacts_prompt_from_diagnostics() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let missing_path = temp_dir.path().join("missing-opencode");
    let secret_prompt = "super secret prompt body";
    let error = run_prompt(&OpencodeRunRequest {
        command_path: missing_path.to_string_lossy().to_string(),
        model: "github-copilot/gpt-5.4-mini".to_string(),
        prompt: secret_prompt.to_string(),
        variant: Some("high".to_string()),
    })
    .expect_err("expected launch failure");

    let error = error
        .downcast::<OpencodeError>()
        .expect("typed opencode error");
    let diagnostics = error.diagnostics_value().to_string();
    assert!(!diagnostics.contains(secret_prompt));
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

fn write_executable_script(path: &Path, contents: &str) {
    fs::write(path, contents).expect("write script");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(path).expect("script metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).expect("set script permissions");
    }
}
