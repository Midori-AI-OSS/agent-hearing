use std::fs;

use bloom_hearing_core::ExternalCommands;

use crate::run_with_dependencies;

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
    fs::write(
        &fake_opencode,
        "#!/bin/sh\nif [ \"$1\" = \"models\" ]; then printf '%s' '{\"id\":\"gpt-oss-20b\",\"variants\":{\"high\":{},\"xhigh\":{}}}{\"id\":\"gpt-oss-120b\",\"variants\":{\"high\":{},\"xhigh\":{}}}'; exit 0; fi\nif [ \"$5\" = \"openai/gpt-oss-20b\" ]; then printf '%s' '{\"type\":\"text\",\"part\":{\"text\":\"# cleaned\"}}'; exit 0; fi\nprintf '%s' '{\"type\":\"text\",\"part\":{\"text\":\"{\\\"answer\\\":\\\"done\\\",\\\"confidence\\\":\\\"high\\\"}\"}}'",
    )
    .expect("write opencode");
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
    }
    let commands = ExternalCommands {
        ffmpeg_command: "/bin/sh".to_string(),
        ffprobe_command: fake_ffprobe.to_string_lossy().to_string(),
        git_command: "/bin/sh".to_string(),
        opencode_command: fake_opencode.to_string_lossy().to_string(),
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
    fs::write(
        &fake_opencode,
        "#!/bin/sh\nif [ \"$1\" = \"models\" ]; then printf '%s' '{\"id\":\"gpt-oss-20b\",\"variants\":{\"high\":{},\"xhigh\":{}}}{\"id\":\"gpt-oss-120b\",\"variants\":{\"high\":{},\"xhigh\":{}}}'; exit 0; fi\nif [ \"$5\" = \"openai/gpt-oss-20b\" ]; then printf '%s' '{\"type\":\"text\",\"part\":{\"text\":\"# cleaned\"}}'; exit 0; fi\nprintf '%s' '{\"type\":\"text\",\"part\":{\"text\":\"{\\\"answer\\\":\\\"done\\\",\\\"confidence\\\":\\\"high\\\"}\"}}'",
    )
    .expect("write opencode");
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
    }
    let commands = ExternalCommands {
        ffmpeg_command: "/bin/sh".to_string(),
        ffprobe_command: fake_ffprobe.to_string_lossy().to_string(),
        git_command: "/bin/sh".to_string(),
        opencode_command: fake_opencode.to_string_lossy().to_string(),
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
