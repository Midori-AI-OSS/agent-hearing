use std::fs;

use bloom_hearing_config::bootstrap_and_load_from_home;
use bloom_hearing_config::fixed_config_path;
use bloom_hearing_contract::CODE_LRM_EXECUTION_FAILED;
use bloom_hearing_core::ExternalCommands;

use crate::run_with_dependencies;

#[test]
fn review_uses_configured_opencode_retry_count_for_success() {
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
        .replace("opencode_retry_count = 6", "opencode_retry_count = 2");
    fs::write(&config_path, config_contents).expect("write config");

    let fake_ffprobe = temp_dir.path().join("fake-ffprobe.sh");
    fs::write(
        &fake_ffprobe,
        "#!/bin/sh\nprintf '{\"format\":{\"duration\":\"5.0\"}}'",
    )
    .expect("write ffprobe");
    let fake_opencode = temp_dir.path().join("fake-opencode.sh");
    let attempt_counter = temp_dir.path().join("review-attempt-count.txt");
    let fake_python = temp_dir.path().join("fake-python.sh");
    let opencode_script = r##"#!/bin/sh
count_file="__COUNT_FILE__"
count=0
if [ -f "$count_file" ]; then
  count=$(cat "$count_file")
fi
count=$((count + 1))
printf '%s' "$count" > "$count_file"
if [ "$count" -lt 3 ]; then
  printf '%s\n' 'review transient stderr' >&2
  exit 17
fi
printf '%s\n' '{"type":"text","part":{"text":"# cleaned after retries"}}'
"##
    .replace("__COUNT_FILE__", &attempt_counter.display().to_string());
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

    let output = run_with_dependencies(
        &[
            "--input".to_string(),
            input_path.to_string_lossy().to_string(),
            "--resolution".to_string(),
            "high".to_string(),
            "--format".to_string(),
            "markdown".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );

    assert_eq!(output.exit_code, 0);
    assert_eq!(output.stdout, "# cleaned after retries\n");
    assert_eq!(
        fs::read_to_string(&attempt_counter).expect("read attempt counter"),
        "3"
    );
}

#[test]
fn review_uses_highest_eligible_lane_implicitly() {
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
        "#!/bin/sh\nif [ \"$1\" = \"models\" ]; then printf '{\"id\":\"gpt-oss-20b\",\"variants\":{\"high\":{},\"xhigh\":{}}}'; exit 0; fi\nprintf '{\"type\":\"text\",\"part\":{\"text\":\"# cleaned\"}}'",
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
    let transcribe_arguments = vec![
        "--input".to_string(),
        input_path.to_string_lossy().to_string(),
        "--resolution".to_string(),
        "low".to_string(),
    ];
    let high_arguments = vec![
        "--input".to_string(),
        input_path.to_string_lossy().to_string(),
        "--resolution".to_string(),
        "high".to_string(),
    ];
    assert_eq!(
        bloom_hearing_transcribe::run_with_dependencies(
            &transcribe_arguments,
            &commands,
            Some(&home_dir)
        )
        .exit_code,
        0
    );
    assert_eq!(
        bloom_hearing_transcribe::run_with_dependencies(
            &high_arguments,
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
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(output.exit_code, 0);
    assert!(output.stdout.contains("IMPLICIT_RESOLUTION_SELECTED"));
    assert!(
        output
            .stdout
            .contains("\"selected_resolution_tier\": \"high\"")
    );
}

#[test]
fn review_explicit_cross_tier_request_fails_with_mismatch() {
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
        "#!/bin/sh\nif [ \"$1\" = \"models\" ]; then printf '{\"id\":\"gpt-oss-20b\",\"variants\":{\"high\":{},\"xhigh\":{}}}'; exit 0; fi\nprintf '{\"type\":\"text\",\"part\":{\"text\":\"# cleaned\"}}'",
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
                "low".to_string()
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
            "--resolution".to_string(),
            "high".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(output.exit_code, 1);
    assert!(output.stdout.contains("RESOLUTION_ARTIFACT_MISMATCH"));
    assert!(
        output
            .stdout
            .contains("\"selected_resolution_tier\": \"high\"")
    );
    assert!(
        output
            .stdout
            .contains("\"artifact_resolution_tier\": \"low\"")
    );
}

#[test]
fn review_retains_lrm_code_and_attaches_opencode_details() {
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
        r#"#!/bin/sh
if [ "$1" = "models" ]; then printf '{"id":"gpt-oss-20b","variants":{"high":{},"xhigh":{}}}'; exit 0; fi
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

    let output = run_with_dependencies(
        &[
            "--input".to_string(),
            input_path.to_string_lossy().to_string(),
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
        "opencode run failed with configured variant, and provider-default retry failed; primary: opencode run returned no text events; error events: UnknownError: configured variant failed; fallback: opencode run failed with exit code 23; stderr: fallback stderr"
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
        envelope["error"]["details"]["opencode"]["primary"]["error_events"][0],
        "UnknownError: configured variant failed"
    );
    assert_eq!(
        envelope["error"]["details"]["opencode"]["fallback"]["stderr_summary"],
        "fallback stderr"
    );
}
