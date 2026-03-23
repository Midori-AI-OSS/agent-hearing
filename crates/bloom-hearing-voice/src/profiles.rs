use std::fs;
use std::io::Write;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use anyhow::Context;
use anyhow::Result;
use serde::Deserialize;
use serde::Serialize;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SampleSummary {
    pub sample_id: String,
    pub file_name: String,
    pub sample_rate_hz: i64,
    pub capture_seconds: i64,
    pub created_at_unix: i64,
    pub kind: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SpeakerProfile {
    pub speaker_slug: String,
    pub display_name: String,
    pub samples: Vec<SampleSummary>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManageVoiceActionResult {
    pub updated: bool,
    pub reason: String,
}

pub fn profile_dir(profiles_dir: &Path, speaker_slug: &str) -> PathBuf {
    profiles_dir.join(speaker_slug)
}

pub fn profile_path(profiles_dir: &Path, speaker_slug: &str) -> PathBuf {
    profile_dir(profiles_dir, speaker_slug).join("profile.toml")
}

pub fn samples_dir(profiles_dir: &Path, speaker_slug: &str) -> PathBuf {
    profile_dir(profiles_dir, speaker_slug).join("samples")
}

pub fn ensure_profile(
    profiles_dir: &Path,
    speaker_slug: &str,
    display_name: &str,
) -> Result<(SpeakerProfile, ManageVoiceActionResult)> {
    let profile_dir = profile_dir(profiles_dir, speaker_slug);
    fs::create_dir_all(samples_dir(profiles_dir, speaker_slug)).with_context(|| {
        format!("failed to create sample directory for speaker `{speaker_slug}`")
    })?;
    let profile_path = profile_dir.join("profile.toml");
    let mut profile = if profile_path.exists() {
        load_profile(profiles_dir, speaker_slug)?
    } else {
        SpeakerProfile {
            speaker_slug: speaker_slug.to_string(),
            display_name: display_name.to_string(),
            samples: Vec::new(),
        }
    };
    let updated = profile.display_name != display_name || !profile_path.exists();
    profile.display_name = display_name.to_string();
    save_profile(profiles_dir, &profile)?;
    let reason = if updated {
        "updated"
    } else {
        "already_present"
    };
    Ok((
        profile,
        ManageVoiceActionResult {
            updated,
            reason: reason.to_string(),
        },
    ))
}

pub fn load_profile(profiles_dir: &Path, speaker_slug: &str) -> Result<SpeakerProfile> {
    let path = profile_path(profiles_dir, speaker_slug);
    let contents = fs::read_to_string(&path)
        .with_context(|| format!("failed to read profile file: {}", path.display()))?;
    toml::from_str(&contents)
        .with_context(|| format!("failed to parse profile file: {}", path.display()))
}

pub fn save_profile(profiles_dir: &Path, profile: &SpeakerProfile) -> Result<()> {
    fs::create_dir_all(samples_dir(profiles_dir, &profile.speaker_slug)).with_context(|| {
        format!(
            "failed to create sample directory for speaker `{}`",
            profile.speaker_slug
        )
    })?;
    let path = profile_path(profiles_dir, &profile.speaker_slug);
    let contents =
        toml::to_string_pretty(profile).context("failed to serialize speaker profile")?;
    fs::write(&path, contents)
        .with_context(|| format!("failed to write profile file: {}", path.display()))?;
    Ok(())
}

pub fn list_profiles(profiles_dir: &Path) -> Result<Vec<SpeakerProfile>> {
    if !profiles_dir.exists() {
        return Ok(Vec::new());
    }
    let mut profiles = Vec::new();
    for entry in fs::read_dir(profiles_dir).with_context(|| {
        format!(
            "failed to read profile directory: {}",
            profiles_dir.display()
        )
    })? {
        let entry = entry?;
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let profile_path = path.join("profile.toml");
        if !profile_path.exists() {
            continue;
        }
        let contents = fs::read_to_string(&profile_path)
            .with_context(|| format!("failed to read profile file: {}", profile_path.display()))?;
        let profile: SpeakerProfile = toml::from_str(&contents)
            .with_context(|| format!("failed to parse profile file: {}", profile_path.display()))?;
        profiles.push(profile);
    }
    profiles.sort_by(|left, right| left.speaker_slug.cmp(&right.speaker_slug));
    Ok(profiles)
}

pub fn store_added_sample(
    profiles_dir: &Path,
    speaker_slug: &str,
    source_file: &Path,
    sample_rate_hz: i64,
) -> Result<(SpeakerProfile, SampleSummary, ManageVoiceActionResult)> {
    let mut profile = if profile_path(profiles_dir, speaker_slug).exists() {
        load_profile(profiles_dir, speaker_slug)?
    } else {
        SpeakerProfile {
            speaker_slug: speaker_slug.to_string(),
            display_name: speaker_slug.to_string(),
            samples: Vec::new(),
        }
    };
    let sample_id = generate_sample_id(speaker_slug);
    let destination = samples_dir(profiles_dir, speaker_slug).join(format!("{sample_id}.wav"));
    fs::create_dir_all(samples_dir(profiles_dir, speaker_slug)).with_context(|| {
        format!("failed to create sample directory for speaker `{speaker_slug}`")
    })?;
    fs::copy(source_file, &destination)
        .with_context(|| format!("failed to copy sample file to {}", destination.display()))?;
    let summary = SampleSummary {
        sample_id: sample_id.clone(),
        file_name: destination
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_string(),
        sample_rate_hz,
        capture_seconds: 0,
        created_at_unix: current_unix_timestamp(),
        kind: "added".to_string(),
    };
    profile.samples.push(summary.clone());
    profile
        .samples
        .sort_by(|left, right| left.sample_id.cmp(&right.sample_id));
    save_profile(profiles_dir, &profile)?;
    Ok((
        profile,
        summary,
        ManageVoiceActionResult {
            updated: true,
            reason: "added".to_string(),
        },
    ))
}

pub fn generate_silent_sample(
    profiles_dir: &Path,
    speaker_slug: &str,
    seconds: i64,
    sample_rate_hz: i64,
) -> Result<(SpeakerProfile, SampleSummary, ManageVoiceActionResult)> {
    let mut profile = if profile_path(profiles_dir, speaker_slug).exists() {
        load_profile(profiles_dir, speaker_slug)?
    } else {
        SpeakerProfile {
            speaker_slug: speaker_slug.to_string(),
            display_name: speaker_slug.to_string(),
            samples: Vec::new(),
        }
    };
    let sample_id = generate_sample_id(speaker_slug);
    let destination = samples_dir(profiles_dir, speaker_slug).join(format!("{sample_id}.wav"));
    fs::create_dir_all(samples_dir(profiles_dir, speaker_slug)).with_context(|| {
        format!("failed to create sample directory for speaker `{speaker_slug}`")
    })?;
    write_silent_wav(&destination, seconds, sample_rate_hz)?;
    let summary = SampleSummary {
        sample_id: sample_id.clone(),
        file_name: destination
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_string(),
        sample_rate_hz,
        capture_seconds: seconds,
        created_at_unix: current_unix_timestamp(),
        kind: "captured".to_string(),
    };
    profile.samples.push(summary.clone());
    profile
        .samples
        .sort_by(|left, right| left.sample_id.cmp(&right.sample_id));
    save_profile(profiles_dir, &profile)?;
    Ok((
        profile,
        summary,
        ManageVoiceActionResult {
            updated: true,
            reason: "captured".to_string(),
        },
    ))
}

pub fn remove_sample(
    profiles_dir: &Path,
    speaker_slug: &str,
    sample_id: &str,
) -> Result<(SpeakerProfile, ManageVoiceActionResult)> {
    let mut profile = load_profile(profiles_dir, speaker_slug)?;
    let original_len = profile.samples.len();
    profile
        .samples
        .retain(|sample| sample.sample_id != sample_id);
    if profile.samples.len() == original_len {
        return Ok((
            profile,
            ManageVoiceActionResult {
                updated: false,
                reason: "not_found".to_string(),
            },
        ));
    }
    let sample_path = samples_dir(profiles_dir, speaker_slug).join(format!("{sample_id}.wav"));
    if sample_path.exists() {
        fs::remove_file(&sample_path)
            .with_context(|| format!("failed to remove sample file: {}", sample_path.display()))?;
    }
    save_profile(profiles_dir, &profile)?;
    Ok((
        profile,
        ManageVoiceActionResult {
            updated: true,
            reason: "removed".to_string(),
        },
    ))
}

fn write_silent_wav(path: &Path, seconds: i64, sample_rate_hz: i64) -> Result<()> {
    let sample_count = seconds.saturating_mul(sample_rate_hz);
    let data_bytes = sample_count.saturating_mul(2);
    let riff_size = 36 + data_bytes;
    let byte_rate = sample_rate_hz.saturating_mul(2);
    let mut file = fs::File::create(path)
        .with_context(|| format!("failed to create wav file: {}", path.display()))?;
    file.write_all(b"RIFF")?;
    file.write_all(&(riff_size as u32).to_le_bytes())?;
    file.write_all(b"WAVEfmt ")?;
    file.write_all(&16_u32.to_le_bytes())?;
    file.write_all(&1_u16.to_le_bytes())?;
    file.write_all(&1_u16.to_le_bytes())?;
    file.write_all(&(sample_rate_hz as u32).to_le_bytes())?;
    file.write_all(&(byte_rate as u32).to_le_bytes())?;
    file.write_all(&2_u16.to_le_bytes())?;
    file.write_all(&16_u16.to_le_bytes())?;
    file.write_all(b"data")?;
    file.write_all(&(data_bytes as u32).to_le_bytes())?;
    file.write_all(&vec![0_u8; data_bytes as usize])?;
    Ok(())
}

fn generate_sample_id(speaker_slug: &str) -> String {
    format!("{}-{}", speaker_slug, current_unix_timestamp())
}

fn current_unix_timestamp() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::ensure_profile;
    use super::generate_silent_sample;
    use super::list_profiles;
    use super::load_profile;
    use super::remove_sample;

    #[test]
    fn profile_lifecycle_round_trip_works() {
        let temp_dir = tempfile::tempdir().expect("temp dir");
        let profiles_dir = temp_dir.path().join("profiles");
        fs::create_dir_all(&profiles_dir).expect("profiles dir");
        let (_profile, ensure_result) =
            ensure_profile(&profiles_dir, "henry", "Henry").expect("ensure profile");
        let (_profile, sample, capture_result) =
            generate_silent_sample(&profiles_dir, "henry", 1, 16000).expect("capture sample");
        let profile = load_profile(&profiles_dir, "henry").expect("load profile");
        let (profile_after_remove, remove_result) =
            remove_sample(&profiles_dir, "henry", &sample.sample_id).expect("remove sample");
        let listed = list_profiles(&profiles_dir).expect("list profiles");
        assert!(ensure_result.updated);
        assert!(capture_result.updated);
        assert_eq!(profile.samples.len(), 1);
        assert!(remove_result.updated);
        assert!(profile_after_remove.samples.is_empty());
        assert_eq!(listed.len(), 1);
    }
}
