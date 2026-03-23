use std::path::Path;
use std::process::Command;

use anyhow::Context;
use bloom_hearing_config::LoadedConfig;
use bloom_hearing_contract::RepoSyncStatus;
use thiserror::Error;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepoSyncContext {
    pub enabled: bool,
    pub attempted: bool,
    pub git_command: String,
    pub repo_path: std::path::PathBuf,
    pub branch: String,
    pub commit_name: String,
    pub commit_email: String,
    pub commit_prefix: String,
    pub remote_url: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepoSyncOutcome {
    pub status: RepoSyncStatus,
}

#[derive(Debug, Error)]
pub enum RepoSyncFailure {
    #[error("voice repo setup failed: {message}")]
    SetupFailed { message: String },
    #[error("auto-clone failed for managed voice repo at {repo_path}")]
    CloneFailed { repo_path: String },
    #[error("git pull failed for managed voice repo at {repo_path}")]
    PullFailed { repo_path: String },
    #[error("failed to inspect managed voice repo status at {repo_path}")]
    InspectFailed { repo_path: String },
    #[error("git add failed for managed voice repo at {repo_path}")]
    AddFailed { repo_path: String },
    #[error("git commit failed for managed voice repo at {repo_path}")]
    CommitFailed { repo_path: String },
    #[error("git push failed for managed voice repo at {repo_path}")]
    PushFailed { repo_path: String },
}

pub fn prepare_mutation_repo(
    config: &LoadedConfig,
    git_command: &str,
) -> Result<RepoSyncContext, RepoSyncFailure> {
    let repo_path = config.paths.voices_dir.clone();
    let remote_url = config.raw.voice_repo.remote_url.trim().to_string();
    let existing_repo = is_git_work_tree(&repo_path);
    let enabled = !remote_url.is_empty() || existing_repo;
    if !enabled {
        return Ok(RepoSyncContext {
            enabled: false,
            attempted: false,
            git_command: git_command.to_string(),
            repo_path,
            branch: config.raw.voice_repo.branch.clone(),
            commit_name: config.raw.voice_repo.commit_name.clone(),
            commit_email: config.raw.voice_repo.commit_email.clone(),
            commit_prefix: config.raw.voice_repo.commit_prefix.clone(),
            remote_url,
        });
    }

    if !existing_repo {
        let parent_dir = repo_path
            .parent()
            .context("voice repo path is missing a parent directory")
            .map_err(|error| RepoSyncFailure::SetupFailed {
                message: error.to_string(),
            })?;
        std::fs::create_dir_all(parent_dir)
            .with_context(|| {
                format!(
                    "failed to create voice repo parent: {}",
                    parent_dir.display()
                )
            })
            .map_err(|error| RepoSyncFailure::SetupFailed {
                message: error.to_string(),
            })?;
        let status = Command::new(git_command)
            .args([
                "clone",
                "--branch",
                &config.raw.voice_repo.branch,
                &remote_url,
                &repo_path.to_string_lossy(),
            ])
            .status()
            .context("failed to execute git clone for managed voice repo")
            .map_err(|_| RepoSyncFailure::CloneFailed {
                repo_path: repo_path.display().to_string(),
            })?;
        if !status.success() {
            return Err(RepoSyncFailure::CloneFailed {
                repo_path: repo_path.display().to_string(),
            });
        }
    }

    let pull_status = Command::new(git_command)
        .args(["pull", "--ff-only", "origin", &config.raw.voice_repo.branch])
        .current_dir(&repo_path)
        .status()
        .context("failed to execute git pull for managed voice repo")
        .map_err(|_| RepoSyncFailure::PullFailed {
            repo_path: repo_path.display().to_string(),
        })?;
    if !pull_status.success() {
        return Err(RepoSyncFailure::PullFailed {
            repo_path: repo_path.display().to_string(),
        });
    }

    Ok(RepoSyncContext {
        enabled: true,
        attempted: true,
        git_command: git_command.to_string(),
        repo_path,
        branch: config.raw.voice_repo.branch.clone(),
        commit_name: config.raw.voice_repo.commit_name.clone(),
        commit_email: config.raw.voice_repo.commit_email.clone(),
        commit_prefix: config.raw.voice_repo.commit_prefix.clone(),
        remote_url,
    })
}

pub fn record_post_edit_sync(
    context: &RepoSyncContext,
    action_label: &str,
    speaker_slug: &str,
) -> Result<RepoSyncOutcome, RepoSyncFailure> {
    if !context.enabled {
        return Ok(RepoSyncOutcome {
            status: RepoSyncStatus::disabled(),
        });
    }
    let status_output = Command::new(&context.git_command)
        .args(["status", "--porcelain"])
        .current_dir(&context.repo_path)
        .output()
        .context("failed to inspect managed voice repo status")
        .map_err(|_| RepoSyncFailure::InspectFailed {
            repo_path: context.repo_path.display().to_string(),
        })?;
    if !status_output.status.success() {
        return Err(RepoSyncFailure::InspectFailed {
            repo_path: context.repo_path.display().to_string(),
        });
    }
    let working_tree_dirty = !String::from_utf8_lossy(&status_output.stdout)
        .trim()
        .is_empty();
    if !working_tree_dirty {
        return Ok(RepoSyncOutcome {
            status: RepoSyncStatus {
                enabled: true,
                attempted: true,
                pull_ok: true,
                commit_ok: true,
                push_ok: true,
            },
        });
    }

    let add_status = Command::new(&context.git_command)
        .args(["add", "."])
        .current_dir(&context.repo_path)
        .status()
        .context("failed to execute git add for managed voice repo")
        .map_err(|_| RepoSyncFailure::AddFailed {
            repo_path: context.repo_path.display().to_string(),
        })?;
    if !add_status.success() {
        return Err(RepoSyncFailure::AddFailed {
            repo_path: context.repo_path.display().to_string(),
        });
    }

    let commit_message = format!(
        "{} {} {}",
        context.commit_prefix, action_label, speaker_slug
    );
    let commit_status = Command::new(&context.git_command)
        .args([
            "-c",
            &format!("user.name={}", context.commit_name),
            "-c",
            &format!("user.email={}", context.commit_email),
            "commit",
            "-m",
            &commit_message,
        ])
        .current_dir(&context.repo_path)
        .status()
        .context("failed to execute git commit for managed voice repo")
        .map_err(|_| RepoSyncFailure::CommitFailed {
            repo_path: context.repo_path.display().to_string(),
        })?;
    if !commit_status.success() {
        return Err(RepoSyncFailure::CommitFailed {
            repo_path: context.repo_path.display().to_string(),
        });
    }

    let push_status = Command::new(&context.git_command)
        .args(["push", "origin", &context.branch])
        .current_dir(&context.repo_path)
        .status()
        .context("failed to execute git push for managed voice repo")
        .map_err(|_| RepoSyncFailure::PushFailed {
            repo_path: context.repo_path.display().to_string(),
        })?;
    if !push_status.success() {
        return Err(RepoSyncFailure::PushFailed {
            repo_path: context.repo_path.display().to_string(),
        });
    }

    Ok(RepoSyncOutcome {
        status: RepoSyncStatus {
            enabled: true,
            attempted: true,
            pull_ok: true,
            commit_ok: true,
            push_ok: true,
        },
    })
}

fn is_git_work_tree(path: &Path) -> bool {
    path.join(".git").exists()
}
