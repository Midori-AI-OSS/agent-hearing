use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::str::FromStr;

use anyhow::Context;
use anyhow::Result;
use bloom_hearing_contract::CODE_CONFIG_INVALID;
use bloom_hearing_contract::ContractFailure;
use bloom_hearing_contract::ResolutionTier;
use serde::Deserialize;
use serde::Serialize;

pub const CONFIG_SCHEMA_VERSION: &str = "1";

const DEFAULT_CONFIG_TEMPLATE: &str = r#"schema_version = "1"

[runtime]
default_output_format = "json"
strict_init = false

[lrm]
review_model = "openai/gpt-oss-20b"
qa_model = "openai/gpt-oss-120b"
review_reasoning_target = "high"
qa_reasoning_target = "high"
review_timeout_sec = 20000
qa_timeout_sec = 20000
opencode_retry_count = 6

[transcribe_defaults]
resolution_tier = "mid"
max_seconds = 0.0
chunk_target_sec = 60.0
chunk_min_sec = 15.0
chunk_max_sec = 90.0
chunk_overlap_sec = 1.0
silence_threshold_db = -38.0
min_silence_sec = 0.5
gpu = false
skip_diarization = false
refresh_cache = false

[paths]
root_dir = "~/.midoriai/bloom-hearing"
cache_dir = "~/.midoriai/bloom-hearing/cache"
artifacts_dir = "~/.midoriai/bloom-hearing/artifacts"
logs_dir = "~/.midoriai/bloom-hearing/logs"
voices_dir = "~/.midoriai/bloom-hearing/voices"

[voices]
profiles_dir = "~/.midoriai/bloom-hearing/voices/profiles"
default_sample_rate_hz = 16000
default_capture_seconds = 10

[voice_repo]
remote_url = ""
repo_path = "~/.midoriai/bloom-hearing/voices"
branch = "main"
commit_name = "Midori AI Bloom Hearing Bot"
commit_email = "midoriai-hearing@local"
commit_prefix = "[manage-voice]"

[prompts]
side_load_dir = "~/.midoriai/bloom-hearing/prompts"
review_prompt_path = ""
qa_prompt_path = ""
"#;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManagedPaths {
    pub home_dir: PathBuf,
    pub config_path: PathBuf,
    pub root_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub artifacts_dir: PathBuf,
    pub runs_dir: PathBuf,
    pub logs_dir: PathBuf,
    pub voices_dir: PathBuf,
    pub profiles_dir: PathBuf,
    pub prompts_dir: PathBuf,
}

impl ManagedPaths {
    pub fn ensure_directories(&self, create_profiles_dir: bool) -> Result<()> {
        let mut paths = vec![
            &self.root_dir,
            &self.cache_dir,
            &self.artifacts_dir,
            &self.runs_dir,
            &self.logs_dir,
            &self.voices_dir,
            &self.prompts_dir,
        ];
        if create_profiles_dir {
            paths.push(&self.profiles_dir);
        }
        for path in paths {
            fs::create_dir_all(path).with_context(|| {
                format!("failed to create managed directory: {}", path.display())
            })?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AppConfig {
    pub schema_version: String,
    pub runtime: RuntimeConfig,
    pub lrm: LrmConfig,
    pub transcribe_defaults: TranscribeDefaults,
    pub paths: PathConfig,
    pub voices: VoicesConfig,
    pub voice_repo: VoiceRepoConfig,
    pub prompts: PromptConfig,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RuntimeConfig {
    pub default_output_format: String,
    pub strict_init: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LrmConfig {
    pub review_model: String,
    pub qa_model: String,
    pub review_reasoning_target: String,
    pub qa_reasoning_target: String,
    pub review_timeout_sec: i64,
    pub qa_timeout_sec: i64,
    pub opencode_retry_count: i64,
}

impl LrmConfig {
    pub fn opencode_retry_count_usize(&self) -> usize {
        validated_opencode_retry_count(self.opencode_retry_count)
            .expect("validated config should keep lrm.opencode_retry_count in range")
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TranscribeDefaults {
    pub resolution_tier: String,
    pub max_seconds: f64,
    pub chunk_target_sec: f64,
    pub chunk_min_sec: f64,
    pub chunk_max_sec: f64,
    pub chunk_overlap_sec: f64,
    pub silence_threshold_db: f64,
    pub min_silence_sec: f64,
    pub gpu: bool,
    pub skip_diarization: bool,
    pub refresh_cache: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PathConfig {
    pub root_dir: String,
    pub cache_dir: String,
    pub artifacts_dir: String,
    pub logs_dir: String,
    pub voices_dir: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct VoicesConfig {
    pub profiles_dir: String,
    pub default_sample_rate_hz: i64,
    pub default_capture_seconds: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct VoiceRepoConfig {
    pub remote_url: String,
    pub repo_path: String,
    pub branch: String,
    pub commit_name: String,
    pub commit_email: String,
    pub commit_prefix: String,
}

impl VoiceRepoConfig {
    pub fn has_remote(&self) -> bool {
        !self.remote_url.trim().is_empty()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PromptConfig {
    pub side_load_dir: String,
    pub review_prompt_path: String,
    pub qa_prompt_path: String,
}

#[derive(Clone, Debug)]
pub struct LoadedConfig {
    pub raw: AppConfig,
    pub paths: ManagedPaths,
}

pub fn default_config_contents() -> &'static str {
    DEFAULT_CONFIG_TEMPLATE
}

pub fn discover_home_dir() -> Result<PathBuf> {
    dirs::home_dir().context("failed to resolve home directory")
}

pub fn fixed_root_dir(home_dir: &Path) -> PathBuf {
    home_dir.join(".midoriai").join("bloom-hearing")
}

pub fn fixed_config_path(home_dir: &Path) -> PathBuf {
    fixed_root_dir(home_dir).join("config.toml")
}

pub fn bootstrap_and_load() -> Result<(LoadedConfig, bool)> {
    let home_dir = discover_home_dir()?;
    bootstrap_and_load_from_home(&home_dir)
}

pub fn bootstrap_and_load_from_home(home_dir: &Path) -> Result<(LoadedConfig, bool)> {
    let root_dir = fixed_root_dir(home_dir);
    fs::create_dir_all(&root_dir)
        .with_context(|| format!("failed to create program root: {}", root_dir.display()))?;
    let config_path = fixed_config_path(home_dir);
    let bootstrap_created = if config_path.exists() {
        false
    } else {
        fs::write(&config_path, default_config_contents()).with_context(|| {
            format!("failed to write default config: {}", config_path.display())
        })?;
        true
    };
    let loaded = load_from_path(home_dir, &config_path)?;
    let repo_missing =
        loaded.raw.voice_repo.has_remote() && !loaded.paths.voices_dir.join(".git").exists();
    loaded.paths.ensure_directories(!repo_missing)?;
    Ok((loaded, bootstrap_created))
}

pub fn load_from_path(home_dir: &Path, config_path: &Path) -> Result<LoadedConfig> {
    let mut contents = fs::read_to_string(config_path)
        .with_context(|| format!("failed to read config file: {}", config_path.display()))?;
    let (sanitized_contents, removed_provider) = strip_lrm_legacy_fields_from_contents(&contents);
    if removed_provider {
        fs::write(config_path, &sanitized_contents)
            .with_context(|| format!("failed to rewrite config file: {}", config_path.display()))?;
        contents = sanitized_contents;
    }
    let raw: AppConfig = toml::from_str(&contents)
        .with_context(|| format!("failed to parse config file: {}", config_path.display()))?;
    validate_config(home_dir, config_path, raw)
}

pub fn config_failure(error: anyhow::Error) -> ContractFailure {
    ContractFailure::runtime(CODE_CONFIG_INVALID, error.to_string())
}

fn validate_config(home_dir: &Path, config_path: &Path, raw: AppConfig) -> Result<LoadedConfig> {
    if raw.schema_version != CONFIG_SCHEMA_VERSION {
        anyhow::bail!("schema_version must be `{CONFIG_SCHEMA_VERSION}`")
    }
    let _validated_opencode_retry_count =
        validated_opencode_retry_count(raw.lrm.opencode_retry_count)?;
    let _validated_tier = ResolutionTier::from_str(&raw.transcribe_defaults.resolution_tier)
        .map_err(|error| anyhow::anyhow!(error))?;

    let fixed_root = fixed_root_dir(home_dir);
    let fixed_cache = fixed_root.join("cache");
    let fixed_artifacts = fixed_root.join("artifacts");
    let fixed_runs = fixed_artifacts.join("runs");
    let fixed_logs = fixed_root.join("logs");
    let fixed_voices = fixed_root.join("voices");
    let fixed_prompts = fixed_root.join("prompts");
    let resolved_root = expand_fixed_path(home_dir, &raw.paths.root_dir)?;
    let resolved_cache = expand_fixed_path(home_dir, &raw.paths.cache_dir)?;
    let resolved_artifacts = expand_fixed_path(home_dir, &raw.paths.artifacts_dir)?;
    let resolved_logs = expand_fixed_path(home_dir, &raw.paths.logs_dir)?;
    let resolved_voices = expand_fixed_path(home_dir, &raw.paths.voices_dir)?;
    let resolved_profiles = expand_fixed_path(home_dir, &raw.voices.profiles_dir)?;
    // voices.profiles_dir is intentionally user-configurable so agents can point to
    // an existing speaker library outside the default managed tree.
    let resolved_repo_path = expand_fixed_path(home_dir, &raw.voice_repo.repo_path)?;
    let resolved_prompts = expand_fixed_path(home_dir, &raw.prompts.side_load_dir)?;
    if resolved_root != fixed_root {
        anyhow::bail!("paths.root_dir must resolve to {}", fixed_root.display())
    }
    if resolved_cache != fixed_cache {
        anyhow::bail!("paths.cache_dir must resolve to {}", fixed_cache.display())
    }
    if resolved_artifacts != fixed_artifacts {
        anyhow::bail!(
            "paths.artifacts_dir must resolve to {}",
            fixed_artifacts.display()
        )
    }
    if resolved_logs != fixed_logs {
        anyhow::bail!("paths.logs_dir must resolve to {}", fixed_logs.display())
    }
    if resolved_voices != fixed_voices {
        anyhow::bail!(
            "paths.voices_dir must resolve to {}",
            fixed_voices.display()
        )
    }
    if resolved_repo_path != fixed_voices {
        anyhow::bail!(
            "voice_repo.repo_path must resolve to {}",
            fixed_voices.display()
        )
    }

    let review_prompt_override = optional_fixed_path(home_dir, &raw.prompts.review_prompt_path)?;
    let qa_prompt_override = optional_fixed_path(home_dir, &raw.prompts.qa_prompt_path)?;
    if let Some(path) = review_prompt_override {
        ensure_under_root(&fixed_root, &path, "prompts.review_prompt_path")?;
    }
    if let Some(path) = qa_prompt_override {
        ensure_under_root(&fixed_root, &path, "prompts.qa_prompt_path")?;
    }
    ensure_under_root(&fixed_root, &resolved_prompts, "prompts.side_load_dir")?;
    if raw.voices.default_sample_rate_hz <= 0 {
        anyhow::bail!("voices.default_sample_rate_hz must be positive")
    }
    if raw.voices.default_capture_seconds <= 0 {
        anyhow::bail!("voices.default_capture_seconds must be positive")
    }

    Ok(LoadedConfig {
        raw,
        paths: ManagedPaths {
            home_dir: home_dir.to_path_buf(),
            config_path: config_path.to_path_buf(),
            root_dir: fixed_root,
            cache_dir: fixed_cache,
            artifacts_dir: fixed_artifacts,
            runs_dir: fixed_runs,
            logs_dir: fixed_logs,
            voices_dir: fixed_voices,
            profiles_dir: resolved_profiles,
            prompts_dir: fixed_prompts,
        },
    })
}

fn ensure_under_root(root_dir: &Path, candidate: &Path, field_name: &str) -> Result<()> {
    if !candidate.starts_with(root_dir) {
        anyhow::bail!("{field_name} must stay under {}", root_dir.display())
    }
    Ok(())
}

fn expand_fixed_path(home_dir: &Path, value: &str) -> Result<PathBuf> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        anyhow::bail!("config path value must not be empty")
    }
    if trimmed == "~" {
        return Ok(home_dir.to_path_buf());
    }
    if let Some(stripped) = trimmed.strip_prefix("~/") {
        return Ok(home_dir.join(stripped));
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        return Ok(path);
    }
    anyhow::bail!("config path values must be absolute or start with `~/`")
}

fn optional_fixed_path(home_dir: &Path, value: &str) -> Result<Option<PathBuf>> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    Ok(Some(expand_fixed_path(home_dir, value)?))
}

fn validated_opencode_retry_count(value: i64) -> Result<usize> {
    if value < 0 {
        anyhow::bail!("lrm.opencode_retry_count must be non-negative")
    }
    let retry_count = usize::try_from(value)
        .map_err(|_| anyhow::anyhow!("lrm.opencode_retry_count is too large"))?;
    retry_count
        .checked_add(1)
        .ok_or_else(|| anyhow::anyhow!("lrm.opencode_retry_count is too large"))?;
    Ok(retry_count)
}

fn strip_lrm_legacy_fields_from_contents(contents: &str) -> (String, bool) {
    let mut lines = Vec::new();
    let mut in_lrm_section = false;
    let mut removed_provider = false;
    for line in contents.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            let section_name = trimmed.trim_start_matches('[').trim_end_matches(']').trim();
            in_lrm_section = section_name == "lrm";
            lines.push(line);
            continue;
        }
        if in_lrm_section && is_legacy_lrm_assignment_line(trimmed) {
            removed_provider = true;
            continue;
        }
        lines.push(line);
    }
    let mut sanitized = lines.join("\n");
    if contents.ends_with('\n') {
        sanitized.push('\n');
    }
    (sanitized, removed_provider)
}

fn is_legacy_lrm_assignment_line(trimmed_line: &str) -> bool {
    if trimmed_line.is_empty() {
        return false;
    }
    let content = trimmed_line.split('#').next().unwrap_or("").trim();
    let Some((key, _value)) = content.split_once('=') else {
        return false;
    };
    let key = key.trim();
    key == "provider" || key == "allow_xhigh_if_supported"
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::bootstrap_and_load_from_home;
    use super::fixed_config_path;
    use super::fixed_root_dir;

    #[test]
    fn bootstrap_writes_default_config() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(&home_dir).expect("home dir");
        let (loaded, bootstrap_created) =
            bootstrap_and_load_from_home(&home_dir).expect("bootstrap config");
        assert!(bootstrap_created);
        assert_eq!(loaded.paths.root_dir, fixed_root_dir(&home_dir));
        assert_eq!(loaded.paths.config_path, fixed_config_path(&home_dir));
        assert_eq!(loaded.raw.lrm.opencode_retry_count, 6);
        assert!(loaded.paths.config_path.exists());
        assert!(loaded.paths.cache_dir.exists());
        assert!(loaded.paths.prompts_dir.exists());
    }

    #[test]
    fn invalid_root_override_is_rejected() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
        let config_path = fixed_config_path(&home_dir);
        fs::write(
            &config_path,
            super::default_config_contents()
                .replace("~/.midoriai/bloom-hearing\"", "~/elsewhere\""),
        )
        .expect("write config");
        let error = super::load_from_path(&home_dir, &config_path).expect_err("config should fail");
        assert!(error.to_string().contains("paths.root_dir"));
    }

    #[test]
    fn non_mid_resolution_tier_is_accepted() {
        for tier in ["high", "low", "mini"] {
            let temp_dir = tempfile::tempdir().expect("temp dir");
            let home_dir = temp_dir.path().join("home");
            fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
            let config_path = fixed_config_path(&home_dir);
            fs::write(
                &config_path,
                super::default_config_contents().replace(
                    "resolution_tier = \"mid\"",
                    &format!("resolution_tier = \"{tier}\""),
                ),
            )
            .expect("write config");
            let loaded = super::load_from_path(&home_dir, &config_path)
                .unwrap_or_else(|e| panic!("resolution_tier = \"{tier}\" should be accepted: {e}"));
            assert_eq!(
                loaded.raw.transcribe_defaults.resolution_tier, tier,
                "resolution_tier should round-trip for tier {tier}"
            );
        }
    }

    #[test]
    fn non_high_reasoning_targets_are_accepted() {
        for (field, replacement) in [
            (
                "review_reasoning_target",
                "review_reasoning_target = \"xhigh\"",
            ),
            ("qa_reasoning_target", "qa_reasoning_target = \"xhigh\""),
        ] {
            let temp_dir = tempfile::tempdir().expect("temp dir");
            let home_dir = temp_dir.path().join("home");
            fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
            let config_path = fixed_config_path(&home_dir);
            let original = format!("{field} = \"high\"");
            fs::write(
                &config_path,
                super::default_config_contents().replace(&original, replacement),
            )
            .expect("write config");
            super::load_from_path(&home_dir, &config_path)
                .unwrap_or_else(|e| panic!("{replacement} should be accepted: {e}"));
        }
    }

    #[test]
    fn zero_opencode_retry_count_is_accepted() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
        let config_path = fixed_config_path(&home_dir);
        fs::write(
            &config_path,
            super::default_config_contents()
                .replace("opencode_retry_count = 6", "opencode_retry_count = 0"),
        )
        .expect("write config");
        let loaded = super::load_from_path(&home_dir, &config_path).expect("config should load");
        assert_eq!(loaded.raw.lrm.opencode_retry_count, 0);
        assert_eq!(loaded.raw.lrm.opencode_retry_count_usize(), 0);
    }

    #[test]
    fn negative_opencode_retry_count_is_rejected() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
        let config_path = fixed_config_path(&home_dir);
        fs::write(
            &config_path,
            super::default_config_contents()
                .replace("opencode_retry_count = 6", "opencode_retry_count = -1"),
        )
        .expect("write config");
        let error = super::load_from_path(&home_dir, &config_path)
            .expect_err("negative retry count should fail");
        assert_eq!(
            error.to_string(),
            "lrm.opencode_retry_count must be non-negative"
        );
    }

    #[test]
    fn custom_profiles_dir_is_accepted() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        let custom_profiles = temp_dir.path().join("my-speakers");
        fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
        let config_path = fixed_config_path(&home_dir);
        let custom_path_str = custom_profiles.display().to_string();
        fs::write(
            &config_path,
            super::default_config_contents().replace(
                "profiles_dir = \"~/.midoriai/bloom-hearing/voices/profiles\"",
                &format!("profiles_dir = \"{custom_path_str}\""),
            ),
        )
        .expect("write config");
        let loaded = super::load_from_path(&home_dir, &config_path)
            .expect("custom profiles_dir should be accepted");
        assert_eq!(loaded.paths.profiles_dir, custom_profiles);
    }

    #[test]
    fn load_strips_legacy_lrm_provider_field() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
        let config_path = fixed_config_path(&home_dir);
        fs::write(
            &config_path,
            super::default_config_contents().replace(
                "[lrm]\nreview_model",
                "[lrm]\nprovider = \"opencode\"\nreview_model",
            ),
        )
        .expect("write config");
        super::load_from_path(&home_dir, &config_path).expect("config should load");
        let rewritten = fs::read_to_string(&config_path).expect("read rewritten config");
        assert!(!rewritten.contains("provider = \"opencode\""));
    }

    #[test]
    fn load_strips_non_opencode_provider_without_failing() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
        let config_path = fixed_config_path(&home_dir);
        fs::write(
            &config_path,
            super::default_config_contents().replace(
                "[lrm]\nreview_model",
                "[lrm]\nprovider = \"custom-backend\"\nreview_model",
            ),
        )
        .expect("write config");
        super::load_from_path(&home_dir, &config_path).expect("config should load");
        let rewritten = fs::read_to_string(&config_path).expect("read rewritten config");
        assert!(!rewritten.contains("provider = \"custom-backend\""));
    }

    #[test]
    fn load_strips_legacy_allow_xhigh_field() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
        let config_path = fixed_config_path(&home_dir);
        fs::write(
            &config_path,
            super::default_config_contents().replace(
                "qa_reasoning_target = \"high\"\nreview_timeout_sec = 20000",
                "qa_reasoning_target = \"high\"\nallow_xhigh_if_supported = false\nreview_timeout_sec = 20000",
            ),
        )
        .expect("write config");
        super::load_from_path(&home_dir, &config_path).expect("config should load");
        let rewritten = fs::read_to_string(&config_path).expect("read rewritten config");
        assert!(!rewritten.contains("allow_xhigh_if_supported"));
    }

    #[test]
    fn empty_reasoning_targets_are_accepted() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(fixed_root_dir(&home_dir)).expect("root dir");
        let config_path = fixed_config_path(&home_dir);
        fs::write(
            &config_path,
            super::default_config_contents()
                .replace(
                    "review_reasoning_target = \"high\"",
                    "review_reasoning_target = \"\"",
                )
                .replace(
                    "qa_reasoning_target = \"high\"",
                    "qa_reasoning_target = \"\"",
                ),
        )
        .expect("write config");
        super::load_from_path(&home_dir, &config_path).expect("config should load");
    }
}
