use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use bloom_hearing_config::discover_home_dir;
use bloom_hearing_config::fixed_root_dir;
use bloom_hearing_contract::CommandMeta;
use bloom_hearing_contract::ContractFailure;
use bloom_hearing_contract::ErrorEnvelope;
use bloom_hearing_contract::default_artifacts;
use bloom_hearing_voice::VoiceMapDocument;
use bloom_hearing_voice::list_profiles;
use bloom_hearing_voice::load_voice_map;
use bloom_hearing_voice::normalize_text;
use serde::Serialize;
use sha2::Digest;
use sha2::Sha256;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ExternalCommands {
    pub ffmpeg_command: String,
    pub ffprobe_command: String,
    pub git_command: String,
    pub opencode_command: String,
    pub python_command: String,
    pub os_name: String,
}

impl Default for ExternalCommands {
    fn default() -> Self {
        Self {
            ffmpeg_command: "ffmpeg".to_string(),
            ffprobe_command: "ffprobe".to_string(),
            git_command: "git".to_string(),
            opencode_command: "opencode".to_string(),
            python_command: "python3".to_string(),
            os_name: env::consts::OS.to_string(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandOutput {
    pub exit_code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn success(stdout: String) -> Self {
        Self {
            exit_code: 0,
            stdout,
            stderr: String::new(),
        }
    }

    pub fn failure(exit_code: i32, stdout: String, stderr: String) -> Self {
        Self {
            exit_code,
            stdout,
            stderr,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManagedRun {
    pub command: String,
    pub meta: CommandMeta,
    pub root_dir: PathBuf,
    pub run_dir: PathBuf,
    pub log_path: PathBuf,
    pub error_path: PathBuf,
    pub pipeline_path: PathBuf,
    pub meta_path: PathBuf,
}

impl ManagedRun {
    pub fn bootstrap(command: &str) -> Result<Self> {
        let home_dir = discover_home_dir()?;
        Self::bootstrap_from_home(command, &home_dir)
    }

    pub fn bootstrap_from_home(command: &str, home_dir: &Path) -> Result<Self> {
        let root_dir = fixed_root_dir(home_dir);
        let artifacts_dir = root_dir.join("artifacts");
        let runs_dir = artifacts_dir.join("runs");
        let logs_dir = root_dir.join("logs");
        fs::create_dir_all(&runs_dir)
            .with_context(|| format!("failed to create runs directory: {}", runs_dir.display()))?;
        fs::create_dir_all(&logs_dir)
            .with_context(|| format!("failed to create logs directory: {}", logs_dir.display()))?;
        let timestamp_unix = current_unix_timestamp();
        let run_id = build_run_id(command, timestamp_unix);
        let meta = CommandMeta::new(run_id.clone(), timestamp_unix);
        let run_dir = runs_dir.join(&run_id);
        fs::create_dir_all(&run_dir)
            .with_context(|| format!("failed to create run directory: {}", run_dir.display()))?;
        let log_path = logs_dir.join(format!("{}-{}.log", command, run_id));
        let error_path = run_dir.join("error.json");
        let pipeline_path = run_dir.join("pipeline.json");
        let meta_path = run_dir.join("meta.json");
        fs::write(
            &log_path,
            format!(
                "command={command}\nrun_id={}\ntimestamp_unix={}\n",
                meta.run_id, meta.timestamp_unix
            ),
        )
        .with_context(|| format!("failed to initialize log file: {}", log_path.display()))?;
        Ok(Self {
            command: command.to_string(),
            meta,
            root_dir,
            run_dir,
            log_path,
            error_path,
            pipeline_path,
            meta_path,
        })
    }

    pub fn append_log_line(&self, line: &str) -> Result<()> {
        let mut file = OpenOptions::new()
            .append(true)
            .open(&self.log_path)
            .with_context(|| format!("failed to open log file: {}", self.log_path.display()))?;
        writeln!(file, "{line}")?;
        Ok(())
    }

    pub fn write_json<T: Serialize>(&self, path: &Path, value: &T) -> Result<()> {
        let contents = format_json_pretty(value)?;
        fs::write(path, contents)
            .with_context(|| format!("failed to write json file: {}", path.display()))?;
        Ok(())
    }

    pub fn write_text(&self, path: &Path, contents: &str) -> Result<()> {
        fs::write(path, contents)
            .with_context(|| format!("failed to write text file: {}", path.display()))?;
        Ok(())
    }

    pub fn write_error_envelope(&self, error: &ContractFailure) -> Result<ErrorEnvelope> {
        let envelope = error.to_envelope(&self.command, self.meta.clone());
        self.write_json(&self.error_path, &envelope)?;
        Ok(envelope)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct VoiceContext {
    pub voice_map: VoiceMapDocument,
    pub profile_display_names: BTreeMap<String, String>,
    pub summary: String,
}

pub fn load_voice_context(voices_dir: &Path, profiles_dir: &Path) -> Result<VoiceContext> {
    let voice_map = load_voice_map(voices_dir)?;
    let profiles = list_profiles(profiles_dir)?;
    let mut profile_display_names = BTreeMap::new();
    let mut summary_lines = Vec::new();
    for profile in profiles {
        summary_lines.push(format!(
            "speaker={} display_name={} samples={}",
            profile.speaker_slug,
            profile.display_name,
            profile.samples.len()
        ));
        profile_display_names.insert(profile.speaker_slug, profile.display_name);
    }
    let summary = if summary_lines.is_empty() {
        "no voice profiles configured".to_string()
    } else {
        summary_lines.join("\n")
    };
    Ok(VoiceContext {
        voice_map,
        profile_display_names,
        summary,
    })
}

pub fn normalize_text_with_context(text: &str, voice_context: &VoiceContext) -> String {
    normalize_text(
        text,
        &voice_context.voice_map,
        &voice_context.profile_display_names,
    )
}

pub fn normalize_speaker_slug(value: &str) -> String {
    let mut slug = String::new();
    let mut previous_dash = false;
    for character in value.trim().to_lowercase().chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character);
            previous_dash = false;
            continue;
        }
        if !previous_dash {
            slug.push('-');
            previous_dash = true;
        }
    }
    slug.trim_matches('-').to_string()
}

pub fn is_supported_platform(os_name: &str) -> bool {
    matches!(os_name, "linux" | "macos")
}

pub fn command_exists(command: &str) -> bool {
    if command.contains(std::path::MAIN_SEPARATOR) {
        return Path::new(command).exists();
    }
    let Some(path_value) = env::var_os("PATH") else {
        return false;
    };
    env::split_paths(&path_value).any(|directory| directory.join(command).exists())
}

pub fn default_missing_artifacts(keys: &[&str]) -> BTreeMap<String, String> {
    default_artifacts(keys)
}

pub fn format_json_pretty<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_string_pretty(value).context("failed to serialize json output")
}

fn current_unix_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

fn build_run_id(command: &str, timestamp_unix: i64) -> String {
    let process_id = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let mut hasher = Sha256::new();
    hasher.update(command.as_bytes());
    hasher.update(timestamp_unix.to_string().as_bytes());
    hasher.update(process_id.to_string().as_bytes());
    hasher.update(nanos.to_string().as_bytes());
    hex::encode(hasher.finalize())[..16].to_string()
}

#[cfg(test)]
mod tests {
    use super::command_exists;
    use super::is_supported_platform;
    use super::normalize_speaker_slug;

    #[test]
    fn supported_platform_contract_is_explicit() {
        assert!(is_supported_platform("linux"));
        assert!(is_supported_platform("macos"));
        assert!(!is_supported_platform("windows"));
    }

    #[test]
    fn speaker_slug_normalization_is_stable() {
        assert_eq!(normalize_speaker_slug("Henry of Midori"), "henry-of-midori");
        assert_eq!(normalize_speaker_slug("  Luna__Riley  "), "luna-riley");
    }

    #[test]
    fn command_exists_handles_missing_binary() {
        assert!(!command_exists("bloom-hearing-command-that-does-not-exist"));
    }
}
