use std::fs;
use std::process::Command;

use bloom_hearing_config::default_config_contents;
use bloom_hearing_core::ExternalCommands;
use serde_json::Value;

use crate::run_with_dependencies;

#[test]
fn manage_voice_ensure_profile_and_list_work() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let home_dir = temp_dir.path().join("home");
    fs::create_dir_all(&home_dir).expect("home dir");
    let commands = ExternalCommands::default();
    let ensure_output = run_with_dependencies(
        &[
            "ensure-profile".to_string(),
            "--speaker".to_string(),
            "henry".to_string(),
            "--display-name".to_string(),
            "Henry".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(ensure_output.exit_code, 0);
    let list_output = run_with_dependencies(
        &[
            "list".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(list_output.exit_code, 0);
    assert!(list_output.stdout.contains("Henry"));
}

#[test]
fn mutating_action_auto_clones_and_pushes_when_repo_is_configured() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let home_dir = temp_dir.path().join("home");
    fs::create_dir_all(&home_dir).expect("home dir");
    let remote_repo = temp_dir.path().join("voices-remote.git");
    let seed_repo = temp_dir.path().join("seed");
    let inspect_repo = temp_dir.path().join("inspect");
    git(["init", "--bare", remote_repo.to_string_lossy().as_ref()]);
    git([
        "--git-dir",
        remote_repo.to_string_lossy().as_ref(),
        "symbolic-ref",
        "HEAD",
        "refs/heads/main",
    ]);
    git(["init", "-b", "main", seed_repo.to_string_lossy().as_ref()]);
    fs::write(seed_repo.join("README.md"), "seed repo\n").expect("write seed file");
    git_in(&seed_repo, ["add", "."]);
    git_in(
        &seed_repo,
        [
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-m",
            "[TEST] Seed voices repo",
        ],
    );
    git_in(
        &seed_repo,
        [
            "remote",
            "add",
            "origin",
            remote_repo.to_string_lossy().as_ref(),
        ],
    );
    git_in(&seed_repo, ["push", "-u", "origin", "main"]);
    write_repo_config(&home_dir, &remote_repo);

    let commands = ExternalCommands {
        ffmpeg_command: "/bin/sh".to_string(),
        ffprobe_command: "/bin/sh".to_string(),
        git_command: "git".to_string(),
        opencode_command: "/bin/sh".to_string(),
        python_command: "/bin/sh".to_string(),
        os_name: "linux".to_string(),
    };
    let output = run_with_dependencies(
        &[
            "ensure-profile".to_string(),
            "--speaker".to_string(),
            "henry".to_string(),
            "--display-name".to_string(),
            "Henry".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(output.exit_code, 0);
    let payload: Value = serde_json::from_str(&output.stdout).expect("parse manage-voice json");
    assert_eq!(payload["result"]["repo_sync"]["enabled"], Value::Bool(true));
    assert_eq!(payload["result"]["repo_sync"]["pull_ok"], Value::Bool(true));
    assert_eq!(
        payload["result"]["repo_sync"]["commit_ok"],
        Value::Bool(true)
    );
    assert_eq!(payload["result"]["repo_sync"]["push_ok"], Value::Bool(true));
    assert!(
        home_dir
            .join(".midoriai/bloom-hearing/voices/.git")
            .exists()
    );
    git([
        "clone",
        remote_repo.to_string_lossy().as_ref(),
        inspect_repo.to_string_lossy().as_ref(),
    ]);
    assert!(inspect_repo.join("profiles/henry/profile.toml").exists());
}

#[test]
fn clone_failure_stops_before_local_profile_write() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let home_dir = temp_dir.path().join("home");
    fs::create_dir_all(&home_dir).expect("home dir");
    let missing_remote = temp_dir.path().join("missing-remote.git");
    write_repo_config(&home_dir, &missing_remote);
    let commands = ExternalCommands {
        ffmpeg_command: "/bin/sh".to_string(),
        ffprobe_command: "/bin/sh".to_string(),
        git_command: "git".to_string(),
        opencode_command: "/bin/sh".to_string(),
        python_command: "/bin/sh".to_string(),
        os_name: "linux".to_string(),
    };
    let output = run_with_dependencies(
        &[
            "ensure-profile".to_string(),
            "--speaker".to_string(),
            "henry".to_string(),
            "--display-name".to_string(),
            "Henry".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(output.exit_code, 1);
    assert!(output.stdout.contains("SYNC_FAILED"));
    assert!(
        !home_dir
            .join(".midoriai/bloom-hearing/voices/profiles/henry/profile.toml")
            .exists()
    );
}

#[test]
fn capture_uses_requested_device_seconds_and_sample_rate() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let home_dir = temp_dir.path().join("home");
    fs::create_dir_all(&home_dir).expect("home dir");
    let args_log = temp_dir.path().join("ffmpeg-args.log");
    let fake_ffmpeg = temp_dir.path().join("fake-ffmpeg.sh");
    fs::write(
        &fake_ffmpeg,
        format!(
            "#!/bin/sh\nout=\"\"\nfor arg in \"$@\"; do\n  out=\"$arg\"\ndone\nprintf '%s\\n' \"$@\" > \"{}\"\nprintf 'RIFFdemo' > \"$out\"\n",
            args_log.to_string_lossy()
        ),
    )
    .expect("write fake ffmpeg");
    make_executable(&fake_ffmpeg);
    let commands = ExternalCommands {
        ffmpeg_command: fake_ffmpeg.to_string_lossy().to_string(),
        ffprobe_command: "/bin/sh".to_string(),
        git_command: "git".to_string(),
        opencode_command: "/bin/sh".to_string(),
        python_command: "/bin/sh".to_string(),
        os_name: "linux".to_string(),
    };
    let output = run_with_dependencies(
        &[
            "capture".to_string(),
            "--speaker".to_string(),
            "henry".to_string(),
            "--seconds".to_string(),
            "3".to_string(),
            "--device".to_string(),
            "pulse:studio-mic".to_string(),
            "--sample-rate".to_string(),
            "22050".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(output.exit_code, 0);
    let payload: Value = serde_json::from_str(&output.stdout).expect("parse manage-voice json");
    assert_eq!(
        payload["result"]["action"],
        Value::String("capture".to_string())
    );
    assert_eq!(
        payload["result"]["sample"]["capture_seconds"],
        Value::Number(3.into())
    );
    assert_eq!(
        payload["result"]["sample"]["sample_rate_hz"],
        Value::Number(22050.into())
    );
    let args = fs::read_to_string(&args_log).expect("read ffmpeg args");
    assert!(args.contains("-f\npulse\n"));
    assert!(args.contains("-sample_rate\n22050\n"));
    assert!(args.contains("-t\n3\n"));
    assert!(args.contains("-i\nstudio-mic\n"));
}

#[test]
fn push_failure_preserves_local_state_and_surfaces_sync_failure() {
    let temp_dir = tempfile::tempdir().expect("temp dir");
    let home_dir = temp_dir.path().join("home");
    fs::create_dir_all(&home_dir).expect("home dir");
    let remote_repo = temp_dir.path().join("voices-remote.git");
    let seed_repo = temp_dir.path().join("seed");
    let inspect_repo = temp_dir.path().join("inspect");
    git(["init", "--bare", remote_repo.to_string_lossy().as_ref()]);
    git([
        "--git-dir",
        remote_repo.to_string_lossy().as_ref(),
        "symbolic-ref",
        "HEAD",
        "refs/heads/main",
    ]);
    git(["init", "-b", "main", seed_repo.to_string_lossy().as_ref()]);
    fs::write(seed_repo.join("README.md"), "seed repo\n").expect("write seed file");
    git_in(&seed_repo, ["add", "."]);
    git_in(
        &seed_repo,
        [
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "commit",
            "-m",
            "[TEST] Seed voices repo",
        ],
    );
    git_in(
        &seed_repo,
        [
            "remote",
            "add",
            "origin",
            remote_repo.to_string_lossy().as_ref(),
        ],
    );
    git_in(&seed_repo, ["push", "-u", "origin", "main"]);
    let reject_hook = remote_repo.join("hooks/pre-receive");
    fs::write(&reject_hook, "#!/bin/sh\nexit 1\n").expect("write reject hook");
    make_executable(&reject_hook);
    write_repo_config(&home_dir, &remote_repo);
    let commands = ExternalCommands {
        ffmpeg_command: "/bin/sh".to_string(),
        ffprobe_command: "/bin/sh".to_string(),
        git_command: "git".to_string(),
        opencode_command: "/bin/sh".to_string(),
        python_command: "/bin/sh".to_string(),
        os_name: "linux".to_string(),
    };
    let output = run_with_dependencies(
        &[
            "ensure-profile".to_string(),
            "--speaker".to_string(),
            "henry".to_string(),
            "--display-name".to_string(),
            "Henry".to_string(),
            "--format".to_string(),
            "json".to_string(),
        ],
        &commands,
        Some(&home_dir),
    );
    assert_eq!(output.exit_code, 1);
    let payload: Value = serde_json::from_str(&output.stdout).expect("parse error envelope");
    assert_eq!(
        payload["error"]["code"],
        Value::String("SYNC_FAILED".to_string())
    );
    assert_eq!(
        payload["error"]["details"]["repo_sync"]["pull_ok"],
        Value::Bool(true)
    );
    assert_eq!(
        payload["error"]["details"]["repo_sync"]["commit_ok"],
        Value::Bool(true)
    );
    assert_eq!(
        payload["error"]["details"]["repo_sync"]["push_ok"],
        Value::Bool(false)
    );
    let local_repo = home_dir.join(".midoriai/bloom-hearing/voices");
    let local_profile = local_repo.join("profiles/henry/profile.toml");
    assert!(local_profile.exists());
    assert_eq!(
        git_stdout_in(&local_repo, ["rev-list", "--count", "origin/main..HEAD"]).trim(),
        "1"
    );
    assert!(
        git_stdout_in(&local_repo, ["log", "-1", "--format=%s"])
            .contains("[manage-voice] ensure-profile henry")
    );
    git([
        "clone",
        remote_repo.to_string_lossy().as_ref(),
        inspect_repo.to_string_lossy().as_ref(),
    ]);
    assert!(!inspect_repo.join("profiles/henry/profile.toml").exists());
}

fn write_repo_config(home_dir: &std::path::Path, remote_repo: &std::path::Path) {
    let config_root = home_dir.join(".midoriai/bloom-hearing");
    fs::create_dir_all(&config_root).expect("config root");
    let config_contents = default_config_contents().replace(
        "remote_url = \"\"",
        &format!("remote_url = \"{}\"", remote_repo.to_string_lossy()),
    );
    fs::write(config_root.join("config.toml"), config_contents).expect("write config");
}

fn git<const N: usize>(arguments: [&str; N]) {
    let status = Command::new("git")
        .args(arguments)
        .status()
        .expect("run git");
    assert!(status.success());
}

fn git_in<const N: usize>(workdir: &std::path::Path, arguments: [&str; N]) {
    let status = Command::new("git")
        .args(arguments)
        .current_dir(workdir)
        .status()
        .expect("run git in dir");
    assert!(status.success());
}

fn git_stdout_in<const N: usize>(workdir: &std::path::Path, arguments: [&str; N]) -> String {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(workdir)
        .output()
        .expect("run git in dir");
    assert!(output.status.success());
    String::from_utf8(output.stdout).expect("git stdout utf-8")
}

fn make_executable(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mut permissions = fs::metadata(path).expect("path metadata").permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(path, permissions).expect("set executable permissions");
    }
}
