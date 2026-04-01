use std::collections::VecDeque;
use std::fs;

use bloom_hearing_config::bootstrap_and_load_from_home;
use bloom_hearing_config::fixed_config_path;
use bloom_hearing_contract::CODE_LRM_EXECUTION_FAILED;
use bloom_hearing_core::ExternalCommands;

use super::ParsedAnswer;
use super::QA_MAX_REPAIR_RETRIES;
use super::build_qa_repair_prompt;
use super::parse_answer_json;
use super::retry_qa_answer;
use crate::run_with_dependencies;

#[test]
fn qa_retry_accepts_first_pass_valid_json_without_continuation() {
    let mut responses = VecDeque::from([r#"{"answer":"done","confidence":"high"}"#.to_string()]);
    let mut calls = Vec::new();
    let mut run_attempt = |prompt: &str, continue_session: bool| -> anyhow::Result<String> {
        calls.push((prompt.to_string(), continue_session));
        Ok(responses.pop_front().expect("response available"))
    };

    let answer = retry_qa_answer("Initial QA prompt", &mut run_attempt).expect("qa success");

    assert_eq!(
        answer,
        ParsedAnswer {
            answer: "done".to_string(),
            confidence: "high".to_string(),
        }
    );
    assert_eq!(calls, vec![("Initial QA prompt".to_string(), false)]);
}

#[test]
fn qa_retry_repairs_with_continuation_after_contract_failure() {
    let mut responses = VecDeque::from([
        r#"{"answer":"done"}"#.to_string(),
        r#"{"answer":"repaired","confidence":"medium"}"#.to_string(),
    ]);
    let mut calls = Vec::new();
    let mut run_attempt = |prompt: &str, continue_session: bool| -> anyhow::Result<String> {
        calls.push((prompt.to_string(), continue_session));
        Ok(responses.pop_front().expect("response available"))
    };

    let answer = retry_qa_answer("Initial QA prompt", &mut run_attempt).expect("qa success");

    assert_eq!(
        answer,
        ParsedAnswer {
            answer: "repaired".to_string(),
            confidence: "medium".to_string(),
        }
    );
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0], ("Initial QA prompt".to_string(), false));
    assert_eq!(
        calls[1],
        (
            build_qa_repair_prompt("qa response missing string field `confidence`"),
            true,
        )
    );
}

#[test]
fn qa_repair_prompt_includes_validation_error_and_json_only_contract() {
    let prompt = build_qa_repair_prompt("qa response missing string field `confidence`");

    assert!(
        prompt.contains("Exact validation error: qa response missing string field `confidence`")
    );
    assert!(prompt.contains("output exactly one compact JSON object only"));
    assert!(prompt.contains("{\"answer\":\"<string>\",\"confidence\":\"<string>\"}"));
    assert!(prompt.contains("exactly two keys: `answer` and `confidence`"));
    assert!(prompt.contains("Do not reply conversationally"));
    assert!(
        prompt.contains("Do not add markdown, code fences, wrappers, explanations, or extra keys")
    );
    assert!(prompt.contains("Do not output any text before or after the JSON object"));
}

#[test]
fn qa_parse_rejects_extra_fields() {
    let error = parse_answer_json(r#"{"answer":"done","confidence":"high","extra":"nope"}"#)
        .expect_err("expected parse failure");

    assert_eq!(
        error.to_string(),
        "qa response contains unexpected field `extra`"
    );
}

#[test]
fn qa_retry_fails_when_confidence_is_missing_from_first_attempt_onward() {
    let mut responses = VecDeque::new();
    for _ in 0..=QA_MAX_REPAIR_RETRIES {
        responses.push_back(r#"{"answer":"still-invalid"}"#.to_string());
    }
    let mut calls = Vec::new();
    let mut run_attempt = |prompt: &str, continue_session: bool| -> anyhow::Result<String> {
        calls.push((prompt.to_string(), continue_session));
        Ok(responses.pop_front().expect("response available"))
    };

    let error = retry_qa_answer("Initial QA prompt", &mut run_attempt).expect_err("qa failure");

    assert_eq!(calls.len(), QA_MAX_REPAIR_RETRIES + 1);
    assert_eq!(calls[0], ("Initial QA prompt".to_string(), false));
    for (prompt, continue_session) in &calls[1..] {
        assert_eq!(
            prompt,
            &build_qa_repair_prompt("qa response missing string field `confidence`")
        );
        assert!(*continue_session);
    }
    assert_eq!(
        error.to_string(),
        "qa response remained invalid after 6 attempts (5 retries); final validation error: qa response missing string field `confidence`; expected compact JSON object exactly like {\"answer\":\"<string>\",\"confidence\":\"<string>\"} with no extra keys or wrapper text"
    );
}

#[test]
fn qa_retry_fails_after_maximum_repair_attempts() {
    let mut responses = VecDeque::from([r#"{}"#.to_string()]);
    for _ in 0..QA_MAX_REPAIR_RETRIES {
        responses.push_back(r#"{"answer":"still-invalid"}"#.to_string());
    }
    let mut calls = Vec::new();
    let mut run_attempt = |prompt: &str, continue_session: bool| -> anyhow::Result<String> {
        calls.push((prompt.to_string(), continue_session));
        Ok(responses.pop_front().expect("response available"))
    };

    let error = retry_qa_answer("Initial QA prompt", &mut run_attempt).expect_err("qa failure");

    assert_eq!(calls.len(), QA_MAX_REPAIR_RETRIES + 1);
    assert_eq!(calls[0], ("Initial QA prompt".to_string(), false));
    assert_eq!(
        calls[1],
        (
            build_qa_repair_prompt("qa response missing string field `answer`"),
            true,
        )
    );
    for (prompt, continue_session) in &calls[2..] {
        assert_eq!(
            prompt,
            &build_qa_repair_prompt("qa response missing string field `confidence`")
        );
        assert!(*continue_session);
    }
    assert_eq!(
        error.to_string(),
        "qa response remained invalid after 6 attempts (5 retries); final validation error: qa response missing string field `confidence`; expected compact JSON object exactly like {\"answer\":\"<string>\",\"confidence\":\"<string>\"} with no extra keys or wrapper text"
    );
}

#[test]
fn qa_uses_configured_opencode_retry_count_for_initial_success() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let home_dir = temp_dir.path().join("home");
    fs::create_dir_all(&home_dir).expect("home dir");
    let input_path = temp_dir.path().join("input.wav");
    fs::write(&input_path, b"voice-data").expect("write input");
    bootstrap_and_load_from_home(&home_dir).expect("bootstrap config");
    let config_path = fixed_config_path(&home_dir);
    let config_contents = fs::read_to_string(&config_path).expect("read config");
    let config_contents = config_contents
        .replace(
            "review_reasoning_target = \"high\"",
            "review_reasoning_target = \"\"",
        )
        .replace(
            "qa_reasoning_target = \"high\"",
            "qa_reasoning_target = \"\"",
        )
        .replace("opencode_retry_count = 6", "opencode_retry_count = 2");
    fs::write(&config_path, config_contents).expect("write config");

    let fake_ffprobe = temp_dir.path().join("fake-ffprobe.sh");
    fs::write(
        &fake_ffprobe,
        "#!/bin/sh\nprintf '{\"format\":{\"duration\":\"5.0\"}}'",
    )
    .expect("write ffprobe");
    let fake_opencode = temp_dir.path().join("fake-opencode.sh");
    let qa_counter = temp_dir.path().join("qa-attempt-count.txt");
    let fake_python = temp_dir.path().join("fake-python.sh");
    let opencode_script = r##"#!/bin/sh
if [ "$1" = "models" ]; then
  printf '%s' '{"id":"gpt-oss-20b","variants":{"high":{},"xhigh":{}}}{"id":"gpt-oss-120b","variants":{"high":{},"xhigh":{}}}'
  exit 0
fi
if [ "$5" = "openai/gpt-oss-20b" ]; then
  printf '%s\n' '{"type":"text","part":{"text":"# cleaned"}}'
  exit 0
fi
count_file="__COUNT_FILE__"
count=0
if [ -f "$count_file" ]; then
  count=$(cat "$count_file")
fi
count=$((count + 1))
printf '%s' "$count" > "$count_file"
if [ "$count" -lt 3 ]; then
  printf '%s\n' 'qa transient stderr' >&2
  exit 17
fi
printf '%s\n' '{"type":"text","part":{"text":"{\"answer\":\"done\",\"confidence\":\"high\"}"}}'
"##
        .replace("__COUNT_FILE__", &qa_counter.display().to_string());
    fs::write(&fake_opencode, opencode_script).expect("write opencode");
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
printf '%s\n' '{"segments":[{"start_sec":0.0,"end_sec":1.0,"text":"Henry says hello"}]}' > "$out"
"#,
    )
    .expect("write python");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut ffprobe_permissions = fs::metadata(&fake_ffprobe)
            .expect("ffprobe metadata")
            .permissions();
        ffprobe_permissions.set_mode(0o755);
        fs::set_permissions(&fake_ffprobe, ffprobe_permissions).expect("set ffprobe permissions");
        let mut opencode_permissions = fs::metadata(&fake_opencode)
            .expect("opencode metadata")
            .permissions();
        opencode_permissions.set_mode(0o755);
        fs::set_permissions(&fake_opencode, opencode_permissions)
            .expect("set opencode permissions");
        let mut python_permissions = fs::metadata(&fake_python)
            .expect("python metadata")
            .permissions();
        python_permissions.set_mode(0o755);
        fs::set_permissions(&fake_python, python_permissions).expect("set python permissions");
    }
    let commands = ExternalCommands {
        ffmpeg_command: "/bin/sh".to_string(),
        ffprobe_command: fake_ffprobe.to_string_lossy().to_string(),
        git_command: "/bin/sh".to_string(),
        opencode_command: fake_opencode.to_string_lossy().to_string(),
        python_command: fake_python.to_string_lossy().to_string(),
        os_name: "linux".to_string(),
    };
    assert_eq!(
        bloom_hearing_transcribe::run_with_dependencies(
            &[
                "--input".to_string(),
                input_path.to_string_lossy().to_string(),
                "--resolution".to_string(),
                "high".to_string()
            ],
            &commands,
            Some(&home_dir)
        )
        .exit_code,
        0
    );
    assert_eq!(
        bloom_hearing_review::run_with_dependencies(
            &[
                "--input".to_string(),
                input_path.to_string_lossy().to_string(),
                "--resolution".to_string(),
                "high".to_string(),
                "--format".to_string(),
                "json".to_string()
            ],
            &commands,
            Some(&home_dir)
        )
        .exit_code,
        0
    );

    let output = run_with_dependencies(
        &[
            "--input".to_string(),
            input_path.to_string_lossy().to_string(),
            "--question".to_string(),
            "What happened?".to_string(),
            "--source".to_string(),
            "artifacts".to_string(),
            "--resolution".to_string(),
            "high".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );

    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.contains("\"answer\": \"done\""));
    assert_eq!(fs::read_to_string(&qa_counter).expect("read counter"), "3");
}

#[test]
fn qa_auto_prefers_same_tier_review_then_artifacts() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let home_dir = temp_dir.path().join("home");
    fs::create_dir_all(&home_dir).expect("home dir");
    let input_path = temp_dir.path().join("input.wav");
    fs::write(&input_path, b"voice-data").expect("write input");
    let fake_ffprobe = temp_dir.path().join("fake-ffprobe.sh");
    fs::write(
        &fake_ffprobe,
        "#!/bin/sh\nprintf '{\"format\":{\"duration\":\"5.0\"}}'",
    )
    .expect("write ffprobe");
    let fake_opencode = temp_dir.path().join("fake-opencode.sh");
    let fake_python = temp_dir.path().join("fake-python.sh");
    fs::write(
        &fake_opencode,
        "#!/bin/sh\nif [ \"$1\" = \"models\" ]; then printf '%s' '{\"id\":\"gpt-oss-20b\",\"variants\":{\"high\":{},\"xhigh\":{}}}{\"id\":\"gpt-oss-120b\",\"variants\":{\"high\":{},\"xhigh\":{}}}'; exit 0; fi\nif [ \"$5\" = \"openai/gpt-oss-20b\" ]; then printf '%s' '{\"type\":\"text\",\"part\":{\"text\":\"# cleaned\"}}'; exit 0; fi\nprintf '%s' '{\"type\":\"text\",\"part\":{\"text\":\"{\\\"answer\\\":\\\"done\\\",\\\"confidence\\\":\\\"high\\\"}\"}}'",
    )
    .expect("write opencode");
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
printf '%s\n' '{"segments":[{"start_sec":0.0,"end_sec":1.0,"text":"Henry says hello"}]}' > "$out"
"#,
    )
    .expect("write python");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut ffprobe_permissions = fs::metadata(&fake_ffprobe)
            .expect("ffprobe metadata")
            .permissions();
        ffprobe_permissions.set_mode(0o755);
        fs::set_permissions(&fake_ffprobe, ffprobe_permissions).expect("set ffprobe permissions");
        let mut opencode_permissions = fs::metadata(&fake_opencode)
            .expect("opencode metadata")
            .permissions();
        opencode_permissions.set_mode(0o755);
        fs::set_permissions(&fake_opencode, opencode_permissions)
            .expect("set opencode permissions");
        let mut python_permissions = fs::metadata(&fake_python)
            .expect("python metadata")
            .permissions();
        python_permissions.set_mode(0o755);
        fs::set_permissions(&fake_python, python_permissions).expect("set python permissions");
    }
    let commands = ExternalCommands {
        ffmpeg_command: "/bin/sh".to_string(),
        ffprobe_command: fake_ffprobe.to_string_lossy().to_string(),
        git_command: "/bin/sh".to_string(),
        opencode_command: fake_opencode.to_string_lossy().to_string(),
        python_command: fake_python.to_string_lossy().to_string(),
        os_name: "linux".to_string(),
    };
    assert_eq!(
        bloom_hearing_transcribe::run_with_dependencies(
            &[
                "--input".to_string(),
                input_path.to_string_lossy().to_string(),
                "--resolution".to_string(),
                "mid".to_string()
            ],
            &commands,
            Some(&home_dir)
        )
        .exit_code,
        0
    );
    assert_eq!(
        bloom_hearing_review::run_with_dependencies(
            &[
                "--input".to_string(),
                input_path.to_string_lossy().to_string(),
                "--resolution".to_string(),
                "mid".to_string(),
                "--format".to_string(),
                "json".to_string()
            ],
            &commands,
            Some(&home_dir)
        )
        .exit_code,
        0
    );
    let output = run_with_dependencies(
        &[
            "--input".to_string(),
            input_path.to_string_lossy().to_string(),
            "--question".to_string(),
            "What happened?".to_string(),
            "--source".to_string(),
            "auto".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.contains("\"source\": \"review\""));
    assert!(output.stdout.contains("IMPLICIT_RESOLUTION_SELECTED"));
}

#[test]
fn qa_auto_falls_back_to_same_tier_artifacts_when_review_is_malformed() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let home_dir = temp_dir.path().join("home");
    fs::create_dir_all(&home_dir).expect("home dir");
    let input_path = temp_dir.path().join("input.wav");
    fs::write(&input_path, b"voice-data").expect("write input");
    let fake_ffprobe = temp_dir.path().join("fake-ffprobe.sh");
    fs::write(
        &fake_ffprobe,
        "#!/bin/sh\nprintf '{\"format\":{\"duration\":\"5.0\"}}'",
    )
    .expect("write ffprobe");
    let fake_opencode = temp_dir.path().join("fake-opencode.sh");
    let fake_python = temp_dir.path().join("fake-python.sh");
    fs::write(
        &fake_opencode,
        "#!/bin/sh\nif [ \"$1\" = \"models\" ]; then printf '%s' '{\"id\":\"gpt-oss-20b\",\"variants\":{\"high\":{},\"xhigh\":{}}}{\"id\":\"gpt-oss-120b\",\"variants\":{\"high\":{},\"xhigh\":{}}}'; exit 0; fi\nif [ \"$5\" = \"openai/gpt-oss-20b\" ]; then printf '%s' '{\"type\":\"text\",\"part\":{\"text\":\"# cleaned\"}}'; exit 0; fi\nprintf '%s' '{\"type\":\"text\",\"part\":{\"text\":\"{\\\"answer\\\":\\\"done\\\",\\\"confidence\\\":\\\"high\\\"}\"}}'",
    )
    .expect("write opencode");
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
printf '%s\n' '{"segments":[{"start_sec":0.0,"end_sec":1.0,"text":"Henry says hello"}]}' > "$out"
"#,
    )
    .expect("write python");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut ffprobe_permissions = fs::metadata(&fake_ffprobe)
            .expect("ffprobe metadata")
            .permissions();
        ffprobe_permissions.set_mode(0o755);
        fs::set_permissions(&fake_ffprobe, ffprobe_permissions).expect("set ffprobe permissions");
        let mut opencode_permissions = fs::metadata(&fake_opencode)
            .expect("opencode metadata")
            .permissions();
        opencode_permissions.set_mode(0o755);
        fs::set_permissions(&fake_opencode, opencode_permissions)
            .expect("set opencode permissions");
        let mut python_permissions = fs::metadata(&fake_python)
            .expect("python metadata")
            .permissions();
        python_permissions.set_mode(0o755);
        fs::set_permissions(&fake_python, python_permissions).expect("set python permissions");
    }
    let commands = ExternalCommands {
        ffmpeg_command: "/bin/sh".to_string(),
        ffprobe_command: fake_ffprobe.to_string_lossy().to_string(),
        git_command: "/bin/sh".to_string(),
        opencode_command: fake_opencode.to_string_lossy().to_string(),
        python_command: fake_python.to_string_lossy().to_string(),
        os_name: "linux".to_string(),
    };
    assert_eq!(
        bloom_hearing_transcribe::run_with_dependencies(
            &[
                "--input".to_string(),
                input_path.to_string_lossy().to_string(),
                "--resolution".to_string(),
                "mid".to_string()
            ],
            &commands,
            Some(&home_dir)
        )
        .exit_code,
        0
    );
    assert_eq!(
        bloom_hearing_review::run_with_dependencies(
            &[
                "--input".to_string(),
                input_path.to_string_lossy().to_string(),
                "--resolution".to_string(),
                "mid".to_string(),
                "--format".to_string(),
                "json".to_string()
            ],
            &commands,
            Some(&home_dir)
        )
        .exit_code,
        0
    );
    let runs_dir = home_dir.join(".midoriai/bloom-hearing/artifacts/runs");
    let review_path = fs::read_dir(&runs_dir)
        .expect("read runs dir")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path().join("review.json"))
        .find(|path| path.exists())
        .expect("find review path");
    fs::write(&review_path, "{not json").expect("corrupt review artifact");
    let output = run_with_dependencies(
        &[
            "--input".to_string(),
            input_path.to_string_lossy().to_string(),
            "--question".to_string(),
            "What happened?".to_string(),
            "--source".to_string(),
            "auto".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.contains("\"source\": \"artifacts\""));
    assert!(output.stdout.contains("IMPLICIT_RESOLUTION_SELECTED"));
}

#[test]
fn qa_retains_lrm_code_and_attaches_opencode_details() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let home_dir = temp_dir.path().join("home");
    fs::create_dir_all(&home_dir).expect("home dir");
    let input_path = temp_dir.path().join("input.wav");
    fs::write(&input_path, b"voice-data").expect("write input");
    let fake_ffprobe = temp_dir.path().join("fake-ffprobe.sh");
    fs::write(
        &fake_ffprobe,
        "#!/bin/sh\nprintf '{\"format\":{\"duration\":\"5.0\"}}'",
    )
    .expect("write ffprobe");
    let fake_opencode = temp_dir.path().join("fake-opencode.sh");
    let fake_python = temp_dir.path().join("fake-python.sh");
    fs::write(
        &fake_opencode,
        r##"#!/bin/sh
if [ "$1" = "models" ]; then printf '%s' '{"id":"gpt-oss-20b","variants":{"high":{},"xhigh":{}}}{"id":"gpt-oss-120b","variants":{"high":{},"xhigh":{}}}'; exit 0; fi
has_variant=0
for argument in "$@"; do
  if [ "$argument" = "--variant" ]; then
    has_variant=1
  fi
done
if [ "$5" = "openai/gpt-oss-20b" ]; then printf '%s' '{"type":"text","part":{"text":"# cleaned"}}'; exit 0; fi
if [ "$has_variant" -eq 1 ]; then
  printf '%s\n' '{"type":"error","error":{"name":"UnknownError","data":{"message":"qa configured variant failed"}}}'
  exit 0
fi
printf '%s\n' 'qa fallback stderr' >&2
exit 19
"##,
    )
    .expect("write opencode");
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
printf '%s\n' '{"segments":[{"start_sec":0.0,"end_sec":1.0,"text":"Henry says hello"}]}' > "$out"
"#,
    )
    .expect("write python");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut ffprobe_permissions = fs::metadata(&fake_ffprobe)
            .expect("ffprobe metadata")
            .permissions();
        ffprobe_permissions.set_mode(0o755);
        fs::set_permissions(&fake_ffprobe, ffprobe_permissions).expect("set ffprobe permissions");
        let mut opencode_permissions = fs::metadata(&fake_opencode)
            .expect("opencode metadata")
            .permissions();
        opencode_permissions.set_mode(0o755);
        fs::set_permissions(&fake_opencode, opencode_permissions)
            .expect("set opencode permissions");
        let mut python_permissions = fs::metadata(&fake_python)
            .expect("python metadata")
            .permissions();
        python_permissions.set_mode(0o755);
        fs::set_permissions(&fake_python, python_permissions).expect("set python permissions");
    }
    let commands = ExternalCommands {
        ffmpeg_command: "/bin/sh".to_string(),
        ffprobe_command: fake_ffprobe.to_string_lossy().to_string(),
        git_command: "/bin/sh".to_string(),
        opencode_command: fake_opencode.to_string_lossy().to_string(),
        python_command: fake_python.to_string_lossy().to_string(),
        os_name: "linux".to_string(),
    };
    assert_eq!(
        bloom_hearing_transcribe::run_with_dependencies(
            &[
                "--input".to_string(),
                input_path.to_string_lossy().to_string(),
                "--resolution".to_string(),
                "high".to_string()
            ],
            &commands,
            Some(&home_dir)
        )
        .exit_code,
        0
    );
    assert_eq!(
        bloom_hearing_review::run_with_dependencies(
            &[
                "--input".to_string(),
                input_path.to_string_lossy().to_string(),
                "--resolution".to_string(),
                "high".to_string(),
                "--format".to_string(),
                "json".to_string()
            ],
            &commands,
            Some(&home_dir)
        )
        .exit_code,
        0
    );

    let output = run_with_dependencies(
        &[
            "--input".to_string(),
            input_path.to_string_lossy().to_string(),
            "--question".to_string(),
            "What happened?".to_string(),
            "--source".to_string(),
            "artifacts".to_string(),
            "--resolution".to_string(),
            "high".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );

    assert_eq!(output.exit_code, 1);
    let envelope: serde_json::Value = serde_json::from_str(&output.stdout).expect("json envelope");
    assert_eq!(envelope["error"]["code"], CODE_LRM_EXECUTION_FAILED);
    assert_eq!(
        envelope["error"]["message"],
        "opencode run failed with configured variant, and provider-default retry failed; primary: opencode run returned no text events; error events: UnknownError: qa configured variant failed; fallback: opencode run failed with exit code 19; stderr: qa fallback stderr"
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["kind"],
        "configured_variant_fallback_failed"
    );
    assert_eq!(envelope["error"]["details"]["opencode"]["attempts"], 7);
    assert_eq!(envelope["error"]["details"]["opencode"]["max_attempts"], 7);
    assert_eq!(envelope["error"]["details"]["opencode"]["exhausted"], true);
    assert_eq!(
        envelope["error"]["details"]["opencode"]["primary"]["kind"],
        "no_text_events"
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["primary"]["attempts"],
        7
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["primary"]["max_attempts"],
        7
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["primary"]["exhausted"],
        true
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["fallback"]["kind"],
        "non_zero_exit"
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["fallback"]["attempts"],
        7
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["fallback"]["max_attempts"],
        7
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["fallback"]["exhausted"],
        true
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["fallback"]["exit_code"],
        19
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["fallback"]["stderr_summary"],
        "qa fallback stderr"
    );
}
