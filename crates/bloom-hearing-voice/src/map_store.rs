use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use serde::Deserialize;
use serde::Serialize;

#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct VoiceMapDocument {
    pub humans: BTreeMap<String, Vec<String>>,
    pub characters: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VoiceMapOperationResult {
    pub updated: bool,
    pub reason: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HumanVariant {
    pub speaker: String,
    pub variant: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CharacterVariant {
    pub speaker: String,
    pub character: String,
    pub variant: String,
}

pub fn voice_map_path(voices_dir: &Path) -> PathBuf {
    voices_dir.join("voice-map.json")
}

pub fn load_voice_map(voices_dir: &Path) -> Result<VoiceMapDocument> {
    let path = voice_map_path(voices_dir);
    if !path.exists() {
        return Ok(VoiceMapDocument::default());
    }
    let contents = fs::read_to_string(&path)
        .with_context(|| format!("failed to read voice map file: {}", path.display()))?;
    serde_json::from_str(&contents)
        .with_context(|| format!("failed to parse voice map file: {}", path.display()))
}

pub fn save_voice_map(voices_dir: &Path, voice_map: &VoiceMapDocument) -> Result<()> {
    let path = voice_map_path(voices_dir);
    let contents =
        serde_json::to_string_pretty(voice_map).context("failed to serialize voice map")?;
    fs::write(&path, contents)
        .with_context(|| format!("failed to write voice map file: {}", path.display()))?;
    Ok(())
}

pub fn add_human_variant(
    voice_map: &mut VoiceMapDocument,
    input: &HumanVariant,
) -> VoiceMapOperationResult {
    let variants = voice_map.humans.entry(input.speaker.clone()).or_default();
    add_unique_value(variants, &input.variant)
}

pub fn remove_human_variant(
    voice_map: &mut VoiceMapDocument,
    input: &HumanVariant,
) -> VoiceMapOperationResult {
    let Some(variants) = voice_map.humans.get_mut(&input.speaker) else {
        return VoiceMapOperationResult {
            updated: false,
            reason: "not_found".to_string(),
        };
    };
    remove_value(variants, &input.variant)
}

pub fn add_character_variant(
    voice_map: &mut VoiceMapDocument,
    input: &CharacterVariant,
) -> VoiceMapOperationResult {
    let speaker_entry = voice_map
        .characters
        .entry(input.speaker.clone())
        .or_default();
    let variants = speaker_entry.entry(input.character.clone()).or_default();
    add_unique_value(variants, &input.variant)
}

pub fn remove_character_variant(
    voice_map: &mut VoiceMapDocument,
    input: &CharacterVariant,
) -> VoiceMapOperationResult {
    let Some(speaker_entry) = voice_map.characters.get_mut(&input.speaker) else {
        return VoiceMapOperationResult {
            updated: false,
            reason: "not_found".to_string(),
        };
    };
    let Some(variants) = speaker_entry.get_mut(&input.character) else {
        return VoiceMapOperationResult {
            updated: false,
            reason: "not_found".to_string(),
        };
    };
    remove_value(variants, &input.variant)
}

pub fn normalize_text(
    text: &str,
    voice_map: &VoiceMapDocument,
    profile_display_names: &BTreeMap<String, String>,
) -> String {
    let mut replacements = Vec::new();
    for (speaker, variants) in &voice_map.humans {
        let replacement = profile_display_names
            .get(speaker)
            .cloned()
            .unwrap_or_else(|| speaker.clone());
        for variant in variants {
            replacements.push((variant.clone(), replacement.clone()));
        }
    }
    for characters in voice_map.characters.values() {
        for (character, variants) in characters {
            for variant in variants {
                replacements.push((variant.clone(), character.clone()));
            }
        }
    }
    replacements.sort_by(|left, right| right.0.len().cmp(&left.0.len()).then(left.0.cmp(&right.0)));
    let mut normalized = text.to_string();
    for (needle, replacement) in replacements {
        normalized = normalized.replace(&needle, &replacement);
    }
    normalized
}

fn add_unique_value(values: &mut Vec<String>, value: &str) -> VoiceMapOperationResult {
    if values.iter().any(|existing| existing == value) {
        return VoiceMapOperationResult {
            updated: false,
            reason: "already_present".to_string(),
        };
    }
    values.push(value.to_string());
    values.sort();
    VoiceMapOperationResult {
        updated: true,
        reason: "added".to_string(),
    }
}

fn remove_value(values: &mut Vec<String>, value: &str) -> VoiceMapOperationResult {
    let original_len = values.len();
    values.retain(|existing| existing != value);
    if values.len() == original_len {
        return VoiceMapOperationResult {
            updated: false,
            reason: "not_found".to_string(),
        };
    }
    VoiceMapOperationResult {
        updated: true,
        reason: "removed".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::CharacterVariant;
    use super::HumanVariant;
    use super::VoiceMapDocument;
    use super::add_character_variant;
    use super::add_human_variant;
    use super::normalize_text;
    use super::remove_character_variant;
    use super::remove_human_variant;

    #[test]
    fn voice_map_updates_are_deterministic() {
        let mut document = VoiceMapDocument::default();
        let human_result = add_human_variant(
            &mut document,
            &HumanVariant {
                speaker: "henry".to_string(),
                variant: "Henri".to_string(),
            },
        );
        let duplicate_result = add_human_variant(
            &mut document,
            &HumanVariant {
                speaker: "henry".to_string(),
                variant: "Henri".to_string(),
            },
        );
        let character_result = add_character_variant(
            &mut document,
            &CharacterVariant {
                speaker: "henry".to_string(),
                character: "Sigi".to_string(),
                variant: "Siggy".to_string(),
            },
        );
        let remove_result = remove_human_variant(
            &mut document,
            &HumanVariant {
                speaker: "henry".to_string(),
                variant: "Henri".to_string(),
            },
        );
        let missing_character = remove_character_variant(
            &mut document,
            &CharacterVariant {
                speaker: "henry".to_string(),
                character: "Sigi".to_string(),
                variant: "Missing".to_string(),
            },
        );
        assert_eq!(human_result.reason, "added");
        assert_eq!(duplicate_result.reason, "already_present");
        assert_eq!(character_result.reason, "added");
        assert_eq!(remove_result.reason, "removed");
        assert_eq!(missing_character.reason, "not_found");
    }

    #[test]
    fn normalization_prefers_longer_variants() {
        let document = VoiceMapDocument {
            humans: BTreeMap::from([(
                "henry".to_string(),
                vec!["Henrietta".to_string(), "Henri".to_string()],
            )]),
            characters: BTreeMap::from([(
                "henry".to_string(),
                BTreeMap::from([("Sigi".to_string(), vec!["Siggy".to_string()])]),
            )]),
        };
        let display_names = BTreeMap::from([("henry".to_string(), "Henry".to_string())]);
        let normalized = normalize_text("Henrietta met Siggy", &document, &display_names);
        assert_eq!(normalized, "Henry met Sigi");
    }
}
