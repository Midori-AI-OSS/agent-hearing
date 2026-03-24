use std::path::Path;
use std::path::PathBuf;

use bloom_hearing_config::bootstrap_and_load;
use bloom_hearing_config::bootstrap_and_load_from_home;
use bloom_hearing_contract::CODE_INPUT_INVALID;
use bloom_hearing_contract::CODE_SYNC_FAILED;
use bloom_hearing_contract::ContractFailure;
use bloom_hearing_contract::RepoSyncStatus;
use bloom_hearing_contract::SuccessEnvelope;
use bloom_hearing_core::CommandOutput;
use bloom_hearing_core::ExternalCommands;
use bloom_hearing_core::ManagedRun;
use bloom_hearing_core::default_missing_artifacts;
use bloom_hearing_core::format_json_pretty;
use bloom_hearing_core::normalize_speaker_slug;
use bloom_hearing_voice::RepoSyncFailure;
use bloom_hearing_voice::SampleSummary;
use bloom_hearing_voice::SpeakerProfile;
use bloom_hearing_voice::capture_sample;
use bloom_hearing_voice::ensure_profile;
use bloom_hearing_voice::list_profiles;
use bloom_hearing_voice::prepare_mutation_repo;
use bloom_hearing_voice::record_post_edit_sync;
use bloom_hearing_voice::remove_sample;
use bloom_hearing_voice::store_added_sample;
use clap::Args;
use clap::Parser;
use clap::Subcommand;
use serde::Serialize;
use serde_json::json;

pub const COMMAND_NAME: &str = "manage-voice";

#[derive(Parser, Debug)]
struct Cli {
    #[command(subcommand)]
    action: Action,

    #[arg(long, default_value = "json", global = true)]
    format: String,
}

#[derive(Subcommand, Debug)]
enum Action {
    Capture(CaptureArgs),
    Add(AddArgs),
    Remove(RemoveArgs),
    List(ListArgs),
    EnsureProfile(EnsureProfileArgs),
}

#[derive(Args, Debug)]
struct CaptureArgs {
    #[arg(long)]
    speaker: String,

    #[arg(long)]
    seconds: Option<i64>,

    #[arg(long)]
    device: Option<String>,

    #[arg(long = "sample-rate")]
    sample_rate: Option<i64>,
}

#[derive(Args, Debug)]
struct AddArgs {
    #[arg(long)]
    speaker: String,

    #[arg(long)]
    file: String,
}

#[derive(Args, Debug)]
struct RemoveArgs {
    #[arg(long)]
    speaker: String,

    #[arg(long = "sample-id")]
    sample_id: String,
}

#[derive(Args, Debug)]
struct ListArgs {
    #[arg(long)]
    speaker: Option<String>,
}

#[derive(Args, Debug)]
struct EnsureProfileArgs {
    #[arg(long)]
    speaker: String,

    #[arg(long = "display-name")]
    display_name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ManageVoiceResult {
    pub speaker: String,
    pub action: String,
    pub updated: bool,
    pub repo_sync: RepoSyncStatus,
    pub reason: String,
    pub profiles: Vec<SpeakerProfile>,
    pub sample: Option<SampleSummary>,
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
        Err(error) => return CommandOutput::failure(2, String::new(), format!("{error}\n")),
    };
    let run = match home_override {
        Some(home_dir) => ManagedRun::bootstrap_from_home(COMMAND_NAME, home_dir),
        None => ManagedRun::bootstrap(COMMAND_NAME),
    };
    let run = match run {
        Ok(run) => run,
        Err(error) => {
            return simple_failure(
                1,
                &format!("failed to bootstrap manage-voice runtime: {error}\n"),
            );
        }
    };
    if cli.format != "json" && cli.format != "text" {
        let failure = ContractFailure::usage(
            bloom_hearing_contract::CODE_USAGE_INVALID,
            format!("unsupported format `{}`; expected json or text", cli.format),
        );
        return emit_failure(&run, &cli.format, failure);
    }
    let loaded_and_bootstrap = match home_override {
        Some(home_dir) => bootstrap_and_load_from_home(home_dir),
        None => bootstrap_and_load(),
    };
    let (loaded, _) = match loaded_and_bootstrap {
        Ok(result) => result,
        Err(error) => {
            return emit_failure(
                &run,
                &cli.format,
                bloom_hearing_config::config_failure(error),
            );
        }
    };

    match cli.action {
        Action::Capture(args) => handle_capture(&run, &cli.format, &loaded, commands, args),
        Action::Add(args) => handle_add(&run, &cli.format, &loaded, commands, args),
        Action::Remove(args) => handle_remove(&run, &cli.format, &loaded, commands, args),
        Action::List(args) => handle_list(&run, &cli.format, &loaded, args),
        Action::EnsureProfile(args) => {
            handle_ensure_profile(&run, &cli.format, &loaded, commands, args)
        }
    }
}

fn handle_capture(
    run: &ManagedRun,
    format: &str,
    loaded: &bloom_hearing_config::LoadedConfig,
    commands: &ExternalCommands,
    args: CaptureArgs,
) -> CommandOutput {
    let speaker = normalize_speaker_slug(&args.speaker);
    if let Some(seconds) = args.seconds
        && seconds <= 0
    {
        let failure = ContractFailure::usage(CODE_INPUT_INVALID, "--seconds must be positive");
        return emit_failure(run, format, failure);
    }
    if let Some(sample_rate) = args.sample_rate
        && sample_rate <= 0
    {
        let failure = ContractFailure::usage(CODE_INPUT_INVALID, "--sample-rate must be positive");
        return emit_failure(run, format, failure);
    }
    let repo_context = match prepare_mutation_repo(loaded, &commands.git_command) {
        Ok(repo_context) => repo_context,
        Err(error) => return emit_sync_failure(run, format, error),
    };
    let seconds = args
        .seconds
        .unwrap_or(loaded.raw.voices.default_capture_seconds);
    let sample_rate = args
        .sample_rate
        .unwrap_or(loaded.raw.voices.default_sample_rate_hz);
    let (profile, sample, action_result) = match capture_sample(
        &loaded.paths.profiles_dir,
        &commands.ffmpeg_command,
        &commands.os_name,
        &speaker,
        seconds,
        sample_rate,
        args.device.as_deref(),
    ) {
        Ok(result) => result,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
            return emit_failure(run, format, failure);
        }
    };
    let repo_sync = match record_post_edit_sync(&repo_context, "capture", &speaker) {
        Ok(outcome) => outcome.status,
        Err(error) => return emit_sync_failure(run, format, error),
    };
    let result = ManageVoiceResult {
        speaker: speaker.clone(),
        action: "capture".to_string(),
        updated: action_result.updated,
        repo_sync,
        reason: action_result.reason,
        profiles: vec![profile],
        sample: Some(sample),
    };
    emit_success(run, format, &loaded.paths.profiles_dir, &speaker, &result)
}

fn handle_add(
    run: &ManagedRun,
    format: &str,
    loaded: &bloom_hearing_config::LoadedConfig,
    commands: &ExternalCommands,
    args: AddArgs,
) -> CommandOutput {
    let speaker = normalize_speaker_slug(&args.speaker);
    let file_path = PathBuf::from(&args.file);
    if !file_path.is_absolute() {
        let failure = ContractFailure::usage(CODE_INPUT_INVALID, "--file must be an absolute path");
        return emit_failure(run, format, failure);
    }
    if !file_path.exists() {
        let failure = ContractFailure::runtime(
            CODE_INPUT_INVALID,
            format!("sample file does not exist: {}", file_path.display()),
        );
        return emit_failure(run, format, failure);
    }
    let repo_context = match prepare_mutation_repo(loaded, &commands.git_command) {
        Ok(repo_context) => repo_context,
        Err(error) => return emit_sync_failure(run, format, error),
    };
    let (profile, sample, action_result) = match store_added_sample(
        &loaded.paths.profiles_dir,
        &speaker,
        &file_path,
        loaded.raw.voices.default_sample_rate_hz,
    ) {
        Ok(result) => result,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
            return emit_failure(run, format, failure);
        }
    };
    let repo_sync = match record_post_edit_sync(&repo_context, "add", &speaker) {
        Ok(outcome) => outcome.status,
        Err(error) => return emit_sync_failure(run, format, error),
    };
    let result = ManageVoiceResult {
        speaker: speaker.clone(),
        action: "add".to_string(),
        updated: action_result.updated,
        repo_sync,
        reason: action_result.reason,
        profiles: vec![profile],
        sample: Some(sample),
    };
    emit_success(run, format, &loaded.paths.profiles_dir, &speaker, &result)
}

fn handle_remove(
    run: &ManagedRun,
    format: &str,
    loaded: &bloom_hearing_config::LoadedConfig,
    commands: &ExternalCommands,
    args: RemoveArgs,
) -> CommandOutput {
    let speaker = normalize_speaker_slug(&args.speaker);
    let repo_context = match prepare_mutation_repo(loaded, &commands.git_command) {
        Ok(repo_context) => repo_context,
        Err(error) => return emit_sync_failure(run, format, error),
    };
    let (profile, action_result) =
        match remove_sample(&loaded.paths.profiles_dir, &speaker, &args.sample_id) {
            Ok(result) => result,
            Err(error) => {
                let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
                return emit_failure(run, format, failure);
            }
        };
    let repo_sync = match record_post_edit_sync(&repo_context, "remove", &speaker) {
        Ok(outcome) => outcome.status,
        Err(error) => return emit_sync_failure(run, format, error),
    };
    let result = ManageVoiceResult {
        speaker: speaker.clone(),
        action: "remove".to_string(),
        updated: action_result.updated,
        repo_sync,
        reason: action_result.reason,
        profiles: vec![profile],
        sample: None,
    };
    emit_success(run, format, &loaded.paths.profiles_dir, &speaker, &result)
}

fn handle_list(
    run: &ManagedRun,
    format: &str,
    loaded: &bloom_hearing_config::LoadedConfig,
    args: ListArgs,
) -> CommandOutput {
    let mut profiles = match list_profiles(&loaded.paths.profiles_dir) {
        Ok(profiles) => profiles,
        Err(error) => {
            let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
            return emit_failure(run, format, failure);
        }
    };
    let speaker = args
        .speaker
        .map(|speaker| normalize_speaker_slug(&speaker))
        .unwrap_or_default();
    if !speaker.is_empty() {
        profiles.retain(|profile| profile.speaker_slug == speaker);
    }
    let result = ManageVoiceResult {
        speaker,
        action: "list".to_string(),
        updated: false,
        repo_sync: RepoSyncStatus::disabled(),
        reason: "listed".to_string(),
        profiles,
        sample: None,
    };
    emit_success(
        run,
        format,
        &loaded.paths.profiles_dir,
        &result.speaker,
        &result,
    )
}

fn handle_ensure_profile(
    run: &ManagedRun,
    format: &str,
    loaded: &bloom_hearing_config::LoadedConfig,
    commands: &ExternalCommands,
    args: EnsureProfileArgs,
) -> CommandOutput {
    let speaker = normalize_speaker_slug(&args.speaker);
    let repo_context = match prepare_mutation_repo(loaded, &commands.git_command) {
        Ok(repo_context) => repo_context,
        Err(error) => return emit_sync_failure(run, format, error),
    };
    let (profile, action_result) =
        match ensure_profile(&loaded.paths.profiles_dir, &speaker, &args.display_name) {
            Ok(result) => result,
            Err(error) => {
                let failure = ContractFailure::runtime(CODE_INPUT_INVALID, error.to_string());
                return emit_failure(run, format, failure);
            }
        };
    let repo_sync = match record_post_edit_sync(&repo_context, "ensure-profile", &speaker) {
        Ok(outcome) => outcome.status,
        Err(error) => return emit_sync_failure(run, format, error),
    };
    let result = ManageVoiceResult {
        speaker: speaker.clone(),
        action: "ensure-profile".to_string(),
        updated: action_result.updated,
        repo_sync,
        reason: action_result.reason,
        profiles: vec![profile],
        sample: None,
    };
    emit_success(run, format, &loaded.paths.profiles_dir, &speaker, &result)
}

fn emit_success(
    run: &ManagedRun,
    format: &str,
    profiles_dir: &Path,
    speaker: &str,
    result: &ManageVoiceResult,
) -> CommandOutput {
    let mut artifacts = default_missing_artifacts(&["profile_toml", "sample_wav"]);
    if !speaker.is_empty() {
        artifacts.insert(
            "profile_toml".to_string(),
            profiles_dir
                .join(speaker)
                .join("profile.toml")
                .to_string_lossy()
                .to_string(),
        );
    }
    if let Some(sample) = &result.sample {
        artifacts.insert(
            "sample_wav".to_string(),
            profiles_dir
                .join(&result.speaker)
                .join("samples")
                .join(format!("{}.wav", sample.sample_id))
                .to_string_lossy()
                .to_string(),
        );
    }
    let envelope = SuccessEnvelope {
        ok: true,
        command: COMMAND_NAME.to_string(),
        meta: run.meta.clone(),
        result: result.clone(),
        artifacts,
        warnings: Vec::new(),
    };
    if format == "json" {
        let stdout = match format_json_pretty(&envelope) {
            Ok(stdout) => format!("{stdout}\n"),
            Err(error) => {
                return simple_failure(
                    1,
                    &format!("failed to serialize manage-voice json: {error}\n"),
                );
            }
        };
        return CommandOutput::success(stdout);
    }
    CommandOutput::success(format!(
        "manage-voice {} {} ({})\n",
        result.action, result.speaker, result.reason
    ))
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
                    &format!("failed to serialize manage-voice error json: {error}\n"),
                );
            }
        };
        return CommandOutput::failure(failure.exit_code, stdout, String::new());
    }
    CommandOutput::failure(
        failure.exit_code,
        String::new(),
        format!(
            "manage-voice failed [{}]: {}\n",
            envelope.error.code, envelope.error.message
        ),
    )
}

fn emit_sync_failure(run: &ManagedRun, format: &str, error: RepoSyncFailure) -> CommandOutput {
    let status = repo_sync_status_from_error(&error);
    let mut failure = ContractFailure::runtime(CODE_SYNC_FAILED, error.to_string());
    failure.error.details.insert(
        "repo_sync".to_string(),
        json!({
            "enabled": status.enabled,
            "attempted": status.attempted,
            "pull_ok": status.pull_ok,
            "commit_ok": status.commit_ok,
            "push_ok": status.push_ok,
        }),
    );
    emit_failure(run, format, failure)
}

fn repo_sync_status_from_error(error: &RepoSyncFailure) -> RepoSyncStatus {
    match error {
        RepoSyncFailure::SetupFailed { .. } => RepoSyncStatus {
            enabled: true,
            attempted: false,
            pull_ok: false,
            commit_ok: false,
            push_ok: false,
        },
        RepoSyncFailure::CloneFailed { .. } => RepoSyncStatus {
            enabled: true,
            attempted: true,
            pull_ok: false,
            commit_ok: false,
            push_ok: false,
        },
        RepoSyncFailure::PullFailed { .. } => RepoSyncStatus {
            enabled: true,
            attempted: true,
            pull_ok: false,
            commit_ok: false,
            push_ok: false,
        },
        RepoSyncFailure::InspectFailed { .. } => RepoSyncStatus {
            enabled: true,
            attempted: true,
            pull_ok: true,
            commit_ok: false,
            push_ok: false,
        },
        RepoSyncFailure::AddFailed { .. } => RepoSyncStatus {
            enabled: true,
            attempted: true,
            pull_ok: true,
            commit_ok: false,
            push_ok: false,
        },
        RepoSyncFailure::CommitFailed { .. } => RepoSyncStatus {
            enabled: true,
            attempted: true,
            pull_ok: true,
            commit_ok: false,
            push_ok: false,
        },
        RepoSyncFailure::PushFailed { .. } => RepoSyncStatus {
            enabled: true,
            attempted: true,
            pull_ok: true,
            commit_ok: true,
            push_ok: false,
        },
    }
}

fn simple_failure(exit_code: i32, stderr: &str) -> CommandOutput {
    CommandOutput::failure(exit_code, String::new(), stderr.to_string())
}

#[cfg(test)]
mod tests;
