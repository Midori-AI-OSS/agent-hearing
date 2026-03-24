use std::collections::BTreeMap;
use std::path::Path;

use bloom_hearing_config::bootstrap_and_load;
use bloom_hearing_config::bootstrap_and_load_from_home;
use bloom_hearing_contract::CODE_CONFIG_INVALID;
use bloom_hearing_contract::CODE_DEPENDENCY_MISSING;
use bloom_hearing_contract::CODE_INIT_CHECK_FAILED;
use bloom_hearing_contract::CODE_PLATFORM_UNSUPPORTED;
use bloom_hearing_contract::ContractFailure;
use bloom_hearing_contract::SuccessEnvelope;
use bloom_hearing_core::CommandOutput;
use bloom_hearing_core::ExternalCommands;
use bloom_hearing_core::ManagedRun;
use bloom_hearing_core::command_exists;
use bloom_hearing_core::default_missing_artifacts;
use bloom_hearing_core::format_json_pretty;
use bloom_hearing_core::is_supported_platform;
use clap::Parser;
use serde::Serialize;
use serde_json::json;

pub const COMMAND_NAME: &str = "init";

#[derive(Parser, Debug)]
struct Cli {
    #[arg(long, default_value = "text")]
    format: String,

    #[arg(long, default_value_t = false)]
    strict: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct CheckResult {
    pub name: String,
    pub ok: bool,
    pub severity: String,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct InitResult {
    pub checks: Vec<CheckResult>,
    pub bootstrap_created: bool,
}

pub fn run_cli(arguments: &[String]) -> CommandOutput {
    run_with_dependencies(arguments, &ExternalCommands::default(), None)
}

pub fn run_with_dependencies(
    arguments: &[String],
    commands: &ExternalCommands,
    home_override: Option<&Path>,
) -> CommandOutput {
    let mut clap_arguments = vec![COMMAND_NAME.to_string()];
    clap_arguments.extend(arguments.iter().cloned());
    let cli = match Cli::try_parse_from(clap_arguments) {
        Ok(cli) => cli,
        Err(error) => {
            return CommandOutput::failure(2, String::new(), format!("{error}\n"));
        }
    };
    run_parsed(cli, commands, home_override)
}

fn run_parsed(
    cli: Cli,
    commands: &ExternalCommands,
    home_override: Option<&Path>,
) -> CommandOutput {
    let run = match home_override {
        Some(home_dir) => ManagedRun::bootstrap_from_home(COMMAND_NAME, home_dir),
        None => ManagedRun::bootstrap(COMMAND_NAME),
    };
    let run = match run {
        Ok(run) => run,
        Err(error) => {
            return simple_failure(1, &format!("failed to bootstrap init runtime: {error}\n"));
        }
    };
    if cli.format != "text" && cli.format != "json" {
        let failure = ContractFailure::usage(
            bloom_hearing_contract::CODE_USAGE_INVALID,
            format!("unsupported format `{}`; expected text or json", cli.format),
        );
        return emit_failure(&run, cli.format.as_str(), failure);
    }

    let mut checks = Vec::new();
    let mut warnings = Vec::new();

    if !is_supported_platform(&commands.os_name) {
        let failure = ContractFailure::runtime(
            CODE_PLATFORM_UNSUPPORTED,
            format!(
                "platform `{}` is unsupported; supported platforms are linux and macos",
                commands.os_name
            ),
        );
        return emit_failure(&run, &cli.format, failure);
    }
    checks.push(CheckResult {
        name: "platform".to_string(),
        ok: true,
        severity: "required".to_string(),
        message: format!("platform `{}` is supported", commands.os_name),
    });

    let loaded_and_bootstrap = match home_override {
        Some(home_dir) => bootstrap_and_load_from_home(home_dir),
        None => bootstrap_and_load(),
    };
    let (loaded, bootstrap_created) = match loaded_and_bootstrap {
        Ok(result) => result,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_CONFIG_INVALID, error.to_string());
            return emit_failure(&run, &cli.format, failure);
        }
    };

    checks.push(CheckResult {
        name: "config".to_string(),
        ok: true,
        severity: "required".to_string(),
        message: format!("config loaded from {}", loaded.paths.config_path.display()),
    });
    let repo_missing =
        loaded.raw.voice_repo.has_remote() && !loaded.paths.voices_dir.join(".git").exists();
    for (path, allow_missing) in [
        (&loaded.paths.root_dir, false),
        (&loaded.paths.cache_dir, false),
        (&loaded.paths.artifacts_dir, false),
        (&loaded.paths.runs_dir, false),
        (&loaded.paths.logs_dir, false),
        (&loaded.paths.voices_dir, false),
        (&loaded.paths.profiles_dir, repo_missing),
        (&loaded.paths.prompts_dir, false),
    ] {
        let writable = (path.exists() && path.is_dir()) || allow_missing;
        checks.push(CheckResult {
            name: format!("writable:{}", path.display()),
            ok: writable,
            severity: "required".to_string(),
            message: if allow_missing {
                format!(
                    "managed directory will be created after repo clone: {}",
                    path.display()
                )
            } else if writable {
                format!("managed directory is present: {}", path.display())
            } else {
                format!(
                    "managed directory is missing or not a directory: {}",
                    path.display()
                )
            },
        });
    }

    checks.push(binary_check("ffmpeg", &commands.ffmpeg_command, true));
    checks.push(binary_check("ffprobe", &commands.ffprobe_command, true));
    checks.push(binary_check("opencode", &commands.opencode_command, true));
    let git_required =
        loaded.raw.voice_repo.has_remote() || loaded.paths.voices_dir.join(".git").exists();
    checks.push(binary_check("git", &commands.git_command, git_required));

    let failed_required = checks
        .iter()
        .any(|check| !check.ok && check.severity == "required");
    for warning_check in checks
        .iter()
        .filter(|check| !check.ok && check.severity == "warning")
    {
        let mut details = BTreeMap::new();
        details.insert("check".to_string(), json!(warning_check.name));
        warnings.push(bloom_hearing_contract::WarningEntry {
            code: CODE_INIT_CHECK_FAILED.to_string(),
            message: warning_check.message.clone(),
            details,
        });
    }
    if failed_required || (cli.strict && !warnings.is_empty()) {
        let mut failure = if failed_required {
            ContractFailure::runtime(
                CODE_DEPENDENCY_MISSING,
                "one or more required init checks failed",
            )
        } else {
            ContractFailure::runtime(
                CODE_INIT_CHECK_FAILED,
                "warning-class init checks failed under --strict",
            )
        };
        failure.error.details.insert(
            "checks".to_string(),
            serde_json::to_value(&checks).unwrap_or_else(|_| json!([])),
        );
        for warning in warnings {
            failure = failure.with_warning(warning);
        }
        return emit_failure(&run, &cli.format, failure);
    }

    let result = InitResult {
        checks,
        bootstrap_created,
    };
    let mut artifacts = default_missing_artifacts(&["config_path"]);
    artifacts.insert(
        "config_path".to_string(),
        loaded.paths.config_path.to_string_lossy().to_string(),
    );
    let envelope = SuccessEnvelope {
        ok: true,
        command: COMMAND_NAME.to_string(),
        meta: run.meta.clone(),
        result,
        artifacts,
        warnings,
    };
    run.write_json(&run.pipeline_path, &envelope).ok();
    emit_success(&cli.format, &envelope)
}

fn binary_check(name: &str, command: &str, required: bool) -> CheckResult {
    let exists = command_exists(command);
    let severity = if required { "required" } else { "warning" };
    let message = if exists {
        format!("dependency `{command}` is available")
    } else if required {
        format!("required dependency `{command}` is missing")
    } else {
        format!("optional dependency `{command}` is missing because repo sync is disabled")
    };
    CheckResult {
        name: name.to_string(),
        ok: exists || !required,
        severity: severity.to_string(),
        message,
    }
}

fn emit_success(format: &str, envelope: &SuccessEnvelope<InitResult>) -> CommandOutput {
    if format == "json" {
        let stdout = match format_json_pretty(envelope) {
            Ok(stdout) => format!("{stdout}\n"),
            Err(error) => {
                return simple_failure(1, &format!("failed to serialize init json: {error}\n"));
            }
        };
        return CommandOutput::success(stdout);
    }
    let passed = envelope
        .result
        .checks
        .iter()
        .filter(|check| check.ok)
        .count();
    let total = envelope.result.checks.len();
    let summary = format!(
        "init ok: {passed}/{total} checks passed; bootstrap_created={}\nconfig={}\n",
        envelope.result.bootstrap_created,
        envelope
            .artifacts
            .get("config_path")
            .cloned()
            .unwrap_or_default()
    );
    CommandOutput::success(summary)
}

fn emit_failure(run: &ManagedRun, format: &str, failure: ContractFailure) -> CommandOutput {
    let envelope = match run.write_error_envelope(&failure) {
        Ok(envelope) => envelope,
        Err(error) => {
            return simple_failure(
                failure.exit_code,
                &format!(
                    "failed to write error envelope: {error}\n{}\n",
                    failure.error.message
                ),
            );
        }
    };
    if format == "json" {
        let stdout = match format_json_pretty(&envelope) {
            Ok(stdout) => format!("{stdout}\n"),
            Err(error) => {
                return simple_failure(
                    1,
                    &format!("failed to serialize init error json: {error}\n"),
                );
            }
        };
        return CommandOutput::failure(failure.exit_code, stdout, String::new());
    }
    let stderr = format!(
        "init failed [{}]: {}\n",
        envelope.error.code, envelope.error.message
    );
    CommandOutput::failure(failure.exit_code, String::new(), stderr)
}

fn simple_failure(exit_code: i32, stderr: &str) -> CommandOutput {
    CommandOutput::failure(exit_code, String::new(), stderr.to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::run_with_dependencies;
    use bloom_hearing_core::ExternalCommands;

    #[test]
    fn init_bootstraps_config_in_json_mode() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(&home_dir).expect("home dir");
        let commands = ExternalCommands {
            ffmpeg_command: "/bin/sh".to_string(),
            ffprobe_command: "/bin/sh".to_string(),
            git_command: "/bin/sh".to_string(),
            opencode_command: "/bin/sh".to_string(),
            python_command: "/bin/sh".to_string(),
            os_name: "linux".to_string(),
        };
        let output = run_with_dependencies(
            &["--format".to_string(), "json".to_string()],
            &commands,
            Some(&home_dir),
        );
        assert_eq!(output.exit_code, 0);
        assert!(output.stdout.contains("\"ok\": true"));
        assert!(
            home_dir
                .join(".midoriai/bloom-hearing/config.toml")
                .exists()
        );
    }

    #[test]
    fn init_rejects_unsupported_platform() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(&home_dir).expect("home dir");
        let commands = ExternalCommands {
            ffmpeg_command: "missing-ffmpeg".to_string(),
            ffprobe_command: "missing-ffprobe".to_string(),
            git_command: "missing-git".to_string(),
            opencode_command: "missing-opencode".to_string(),
            python_command: "missing-python".to_string(),
            os_name: "windows".to_string(),
        };
        let output = run_with_dependencies(
            &["--format".to_string(), "json".to_string()],
            &commands,
            Some(&home_dir),
        );
        assert_eq!(output.exit_code, 1);
        assert!(output.stdout.contains("PLATFORM_UNSUPPORTED"));
    }
}
