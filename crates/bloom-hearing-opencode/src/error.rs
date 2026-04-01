use std::fmt;

use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[non_exhaustive]
#[serde(rename_all = "snake_case")]
pub enum OpencodeErrorKind {
    LaunchFailed,
    NonZeroExit,
    StdoutInvalidUtf8,
    StderrInvalidUtf8,
    EventParseFailed,
    NoTextEvents,
    ConfiguredVariantFallbackFailed,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[non_exhaustive]
pub struct OpencodeError {
    pub kind: OpencodeErrorKind,
    pub message: String,
    pub command_path: String,
    pub model: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configured_variant: Option<String>,
    pub variant: String,
    pub continue_session: bool,
    pub attempts: i64,
    pub max_attempts: i64,
    pub exhausted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stderr_summary: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub error_events: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observed_event_types: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parsed_event_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause_summary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_line_number: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub utf8_stream: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub primary: Option<Box<OpencodeError>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback: Option<Box<OpencodeError>>,
}

impl OpencodeError {
    pub fn diagnostics_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or_else(|_| Value::String(self.message.clone()))
    }
}

impl fmt::Display for OpencodeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for OpencodeError {}
