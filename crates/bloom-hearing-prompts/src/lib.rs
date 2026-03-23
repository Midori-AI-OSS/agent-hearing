use std::fs;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use bloom_hearing_config::LoadedConfig;
use serde::Deserialize;
use serde::Serialize;

const REVIEW_PROMPT_JSON: &str = include_str!("../assets/review.json");
const QA_PROMPT_JSON: &str = include_str!("../assets/qa.json");

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PromptDefinition {
    pub name: String,
    pub version: String,
    pub system: String,
    pub user_template: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PromptSet {
    pub review: PromptDefinition,
    pub qa: PromptDefinition,
}

impl PromptSet {
    pub fn load(config: &LoadedConfig) -> Result<Self> {
        Ok(Self {
            review: load_prompt(config, PromptKind::Review)?,
            qa: load_prompt(config, PromptKind::Qa)?,
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PromptKind {
    Review,
    Qa,
}

impl PromptKind {
    fn file_name(&self) -> &'static str {
        match self {
            Self::Review => "review.json",
            Self::Qa => "qa.json",
        }
    }

    fn built_in_contents(&self) -> &'static str {
        match self {
            Self::Review => REVIEW_PROMPT_JSON,
            Self::Qa => QA_PROMPT_JSON,
        }
    }

    fn override_path(&self, config: &LoadedConfig) -> Option<PathBuf> {
        let value = match self {
            Self::Review => config.raw.prompts.review_prompt_path.trim(),
            Self::Qa => config.raw.prompts.qa_prompt_path.trim(),
        };
        if value.is_empty() {
            None
        } else {
            Some(expand_prompt_path(config, value))
        }
    }
}

pub fn render_template(prompt: &PromptDefinition, replacements: &[(&str, String)]) -> String {
    let mut rendered = prompt.user_template.clone();
    for (key, value) in replacements {
        rendered = rendered.replace(&format!("{{{{{key}}}}}"), value);
    }
    format!("SYSTEM:\n{}\n\nUSER:\n{}", prompt.system, rendered)
}

fn load_prompt(config: &LoadedConfig, prompt_kind: PromptKind) -> Result<PromptDefinition> {
    if let Some(path) = prompt_kind.override_path(config) {
        return load_prompt_file(&path);
    }
    let side_load_path = config.paths.prompts_dir.join(prompt_kind.file_name());
    if side_load_path.exists() {
        return load_prompt_file(&side_load_path);
    }
    serde_json::from_str(prompt_kind.built_in_contents()).with_context(|| {
        format!(
            "failed to parse built-in prompt asset: {}",
            prompt_kind.file_name()
        )
    })
}

fn load_prompt_file(path: &PathBuf) -> Result<PromptDefinition> {
    let contents = fs::read_to_string(path)
        .with_context(|| format!("failed to read prompt file: {}", path.display()))?;
    serde_json::from_str(&contents)
        .with_context(|| format!("failed to parse prompt file: {}", path.display()))
}

fn expand_prompt_path(config: &LoadedConfig, value: &str) -> PathBuf {
    if let Some(stripped) = value.strip_prefix("~/") {
        return config.paths.home_dir.join(stripped);
    }
    PathBuf::from(value)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use bloom_hearing_config::bootstrap_and_load_from_home;

    use super::PromptDefinition;
    use super::PromptSet;
    use super::render_template;

    #[test]
    fn prompt_side_load_overrides_builtin() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let home_dir = temp_dir.path().join("home");
        fs::create_dir_all(&home_dir).expect("home dir");
        let (config, _) = bootstrap_and_load_from_home(&home_dir).expect("bootstrap config");
        let override_prompt = PromptDefinition {
            name: "review".to_string(),
            version: "test".to_string(),
            system: "override system".to_string(),
            user_template: "hello {{name}}".to_string(),
        };
        fs::write(
            config.paths.prompts_dir.join("review.json"),
            serde_json::to_string_pretty(&override_prompt).expect("serialize prompt"),
        )
        .expect("write prompt");
        let prompt_set = PromptSet::load(&config).expect("load prompt set");
        assert_eq!(prompt_set.review, override_prompt);
        assert_eq!(
            render_template(&prompt_set.review, &[("name", "Luna".to_string())]),
            "SYSTEM:\noverride system\n\nUSER:\nhello Luna"
        );
    }
}
