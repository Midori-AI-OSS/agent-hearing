use std::collections::BTreeMap;

use serde::Deserialize;
use serde::Serialize;
use serde_json::Value;

pub const ENVELOPE_SCHEMA_VERSION: &str = "1.0";

pub const CODE_CONFIG_INVALID: &str = "CONFIG_INVALID";
pub const CODE_DEPENDENCY_MISSING: &str = "DEPENDENCY_MISSING";
pub const CODE_INIT_CHECK_FAILED: &str = "INIT_CHECK_FAILED";
pub const CODE_INPUT_INVALID: &str = "INPUT_INVALID";
pub const CODE_LRM_EXECUTION_FAILED: &str = "LRM_EXECUTION_FAILED";
pub const CODE_PLATFORM_UNSUPPORTED: &str = "PLATFORM_UNSUPPORTED";
pub const CODE_RESOLUTION_ARTIFACT_MISMATCH: &str = "RESOLUTION_ARTIFACT_MISMATCH";
pub const CODE_RESOLUTION_INVALID: &str = "RESOLUTION_INVALID";
pub const CODE_RESOLUTION_SOURCE_MISSING: &str = "RESOLUTION_SOURCE_MISSING";
pub const CODE_SYNC_FAILED: &str = "SYNC_FAILED";
pub const CODE_USAGE_INVALID: &str = "USAGE_INVALID";

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CommandMeta {
    pub schema_version: String,
    pub run_id: String,
    pub timestamp_unix: i64,
}

impl CommandMeta {
    pub fn new(run_id: String, timestamp_unix: i64) -> Self {
        Self {
            schema_version: ENVELOPE_SCHEMA_VERSION.to_string(),
            run_id,
            timestamp_unix,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WarningEntry {
    pub code: String,
    pub message: String,
    pub details: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ErrorInfo {
    pub code: String,
    pub message: String,
    pub details: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SuccessEnvelope<R> {
    pub ok: bool,
    pub command: String,
    pub meta: CommandMeta,
    pub result: R,
    pub artifacts: BTreeMap<String, String>,
    pub warnings: Vec<WarningEntry>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ErrorEnvelope {
    pub ok: bool,
    pub command: String,
    pub meta: CommandMeta,
    pub error: ErrorInfo,
    pub warnings: Vec<WarningEntry>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelectionMode {
    Explicit,
    Implicit,
}

impl SelectionMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Explicit => "explicit",
            Self::Implicit => "implicit",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct RepoSyncStatus {
    pub enabled: bool,
    pub attempted: bool,
    pub pull_ok: bool,
    pub commit_ok: bool,
    pub push_ok: bool,
}

impl RepoSyncStatus {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            attempted: false,
            pull_ok: false,
            commit_ok: false,
            push_ok: false,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContractFailure {
    pub exit_code: i32,
    pub error: ErrorInfo,
    pub warnings: Vec<WarningEntry>,
}

impl ContractFailure {
    pub fn runtime(code: &str, message: impl Into<String>) -> Self {
        Self {
            exit_code: 1,
            error: ErrorInfo {
                code: code.to_string(),
                message: message.into(),
                details: BTreeMap::new(),
            },
            warnings: Vec::new(),
        }
    }

    pub fn usage(code: &str, message: impl Into<String>) -> Self {
        Self {
            exit_code: 2,
            error: ErrorInfo {
                code: code.to_string(),
                message: message.into(),
                details: BTreeMap::new(),
            },
            warnings: Vec::new(),
        }
    }

    pub fn with_detail(mut self, key: &str, value: Value) -> Self {
        self.error.details.insert(key.to_string(), value);
        self
    }

    pub fn with_warning(mut self, warning: WarningEntry) -> Self {
        self.warnings.push(warning);
        self
    }

    pub fn to_envelope(&self, command: &str, meta: CommandMeta) -> ErrorEnvelope {
        ErrorEnvelope {
            ok: false,
            command: command.to_string(),
            meta,
            error: self.error.clone(),
            warnings: self.warnings.clone(),
        }
    }
}

pub fn default_artifacts(keys: &[&str]) -> BTreeMap<String, String> {
    let mut artifacts = BTreeMap::new();
    for key in keys {
        artifacts.insert((*key).to_string(), String::new());
    }
    artifacts
}
