use std::path::Path;

use bloom_hearing_config::bootstrap_and_load;
use bloom_hearing_config::bootstrap_and_load_from_home;
use bloom_hearing_contract::ContractFailure;
use bloom_hearing_contract::SuccessEnvelope;
use bloom_hearing_core::CommandOutput;
use bloom_hearing_core::ExternalCommands;
use bloom_hearing_core::ManagedRun;
use bloom_hearing_core::default_missing_artifacts;
use bloom_hearing_core::format_json_pretty;
use bloom_hearing_core::normalize_speaker_slug;
use bloom_hearing_voice::CharacterVariant;
use bloom_hearing_voice::HumanVariant;
use bloom_hearing_voice::VoiceMapDocument;
use bloom_hearing_voice::add_character_variant;
use bloom_hearing_voice::add_human_variant;
use bloom_hearing_voice::load_voice_map;
use bloom_hearing_voice::remove_character_variant;
use bloom_hearing_voice::remove_human_variant;
use bloom_hearing_voice::save_voice_map;
use clap::Args;
use clap::Parser;
use clap::Subcommand;
use serde::Serialize;

pub const COMMAND_NAME: &str = "voice-map";

#[derive(Parser, Debug)]
struct Cli {
    #[command(subcommand)]
    action: Action,

    #[arg(long, default_value = "json", global = true)]
    format: String,
}

#[derive(Subcommand, Debug)]
enum Action {
    AddHuman(SpeakerVariantArgs),
    RemoveHuman(SpeakerVariantArgs),
    AddCharacter(CharacterVariantArgs),
    RemoveCharacter(CharacterVariantArgs),
    List(ListArgs),
}

#[derive(Args, Debug)]
struct SpeakerVariantArgs {
    #[arg(long)]
    speaker: String,

    #[arg(long)]
    variant: String,
}

#[derive(Args, Debug)]
struct CharacterVariantArgs {
    #[arg(long)]
    speaker: String,

    #[arg(long)]
    character: String,

    #[arg(long)]
    variant: String,
}

#[derive(Args, Debug)]
struct ListArgs {
    #[arg(long)]
    speaker: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct VoiceMapResult {
    pub updated: bool,
    pub reason: String,
    pub mappings: VoiceMapDocument,
}

pub fn run_cli(arguments: &[String]) -> CommandOutput {
    run_with_dependencies(arguments, &ExternalCommands::default(), None)
}

pub fn run_with_dependencies(
    arguments: &[String],
    _commands: &ExternalCommands,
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
                &format!("failed to bootstrap voice-map runtime: {error}\n"),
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
    let mut document = match load_voice_map(&loaded.paths.voices_dir) {
        Ok(document) => document,
        Err(error) => {
            let failure = ContractFailure::runtime(
                bloom_hearing_contract::CODE_INPUT_INVALID,
                error.to_string(),
            );
            return emit_failure(&run, &cli.format, failure);
        }
    };
    let (updated, reason) = match cli.action {
        Action::AddHuman(args) => {
            let result = add_human_variant(
                &mut document,
                &HumanVariant {
                    speaker: normalize_speaker_slug(&args.speaker),
                    variant: args.variant,
                },
            );
            (result.updated, result.reason)
        }
        Action::RemoveHuman(args) => {
            let result = remove_human_variant(
                &mut document,
                &HumanVariant {
                    speaker: normalize_speaker_slug(&args.speaker),
                    variant: args.variant,
                },
            );
            (result.updated, result.reason)
        }
        Action::AddCharacter(args) => {
            let result = add_character_variant(
                &mut document,
                &CharacterVariant {
                    speaker: normalize_speaker_slug(&args.speaker),
                    character: args.character,
                    variant: args.variant,
                },
            );
            (result.updated, result.reason)
        }
        Action::RemoveCharacter(args) => {
            let result = remove_character_variant(
                &mut document,
                &CharacterVariant {
                    speaker: normalize_speaker_slug(&args.speaker),
                    character: args.character,
                    variant: args.variant,
                },
            );
            (result.updated, result.reason)
        }
        Action::List(args) => {
            if let Some(speaker) = args.speaker {
                document
                    .humans
                    .retain(|key, _| key == &normalize_speaker_slug(&speaker));
                document
                    .characters
                    .retain(|key, _| key == &normalize_speaker_slug(&speaker));
            }
            (false, "listed".to_string())
        }
    };
    if reason != "listed"
        && let Err(error) = save_voice_map(&loaded.paths.voices_dir, &document)
    {
        let failure = ContractFailure::runtime(
            bloom_hearing_contract::CODE_INPUT_INVALID,
            error.to_string(),
        );
        return emit_failure(&run, &cli.format, failure);
    }
    let result = VoiceMapResult {
        updated,
        reason,
        mappings: document,
    };
    let mut artifacts = default_missing_artifacts(&["voice_map_json"]);
    artifacts.insert(
        "voice_map_json".to_string(),
        loaded
            .paths
            .voices_dir
            .join("voice-map.json")
            .to_string_lossy()
            .to_string(),
    );
    let envelope = SuccessEnvelope {
        ok: true,
        command: COMMAND_NAME.to_string(),
        meta: run.meta.clone(),
        result,
        artifacts,
        warnings: Vec::new(),
    };
    emit_success(&cli.format, &envelope)
}

fn emit_success(format: &str, envelope: &SuccessEnvelope<VoiceMapResult>) -> CommandOutput {
    if format == "json" {
        let stdout = match format_json_pretty(envelope) {
            Ok(stdout) => format!("{stdout}\n"),
            Err(error) => {
                return simple_failure(
                    1,
                    &format!("failed to serialize voice-map json: {error}\n"),
                );
            }
        };
        return CommandOutput::success(stdout);
    }
    CommandOutput::success(format!(
        "voice-map {} ({})\n",
        envelope.result.reason, envelope.result.updated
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
                    &format!("failed to serialize voice-map error json: {error}\n"),
                );
            }
        };
        return CommandOutput::failure(failure.exit_code, stdout, String::new());
    }
    CommandOutput::failure(
        failure.exit_code,
        String::new(),
        format!(
            "voice-map failed [{}]: {}\n",
            envelope.error.code, envelope.error.message
        ),
    )
}

fn simple_failure(exit_code: i32, stderr: &str) -> CommandOutput {
    CommandOutput::failure(exit_code, String::new(), stderr.to_string())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use bloom_hearing_core::ExternalCommands;

    use super::run_with_dependencies;

    #[test]
    fn voice_map_add_and_list_round_trip() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(&home_dir).expect("home dir");
        let commands = ExternalCommands::default();
        let add_output = run_with_dependencies(
            &[
                "add-human".to_string(),
                "--speaker".to_string(),
                "Henry".to_string(),
                "--variant".to_string(),
                "Henri".to_string(),
            ],
            &commands,
            Some(&home_dir),
        );
        assert_eq!(add_output.exit_code, 0);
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
        assert!(list_output.stdout.contains("Henri"));
    }
}
