use mxbot_common::config::{MatrixConfig, SecurityConfig};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
pub struct Config {
    pub matrix: MatrixConfig,
    pub whisper: WhisperConfig,
    #[serde(default)]
    pub transcription: TranscriptionConfig,
    #[serde(default)]
    pub security: SecurityConfig,
}

#[derive(Deserialize)]
pub struct WhisperConfig {
    /// Base URL of the faster-whisper HTTP API, e.g. "http://whisper:9000"
    pub url: String,
    /// Timeout in seconds for a single transcription request (default: 120)
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    /// Maximum audio file size in bytes the bot will attempt to transcribe.
    /// Files larger than this are rejected with a user-visible error.
    /// Default: 50 MiB.
    #[serde(default = "default_max_file_bytes")]
    pub max_file_bytes: u64,
}

/// Also the bot's runtime settings (`!admin set language de`).
#[derive(Deserialize, Serialize, Clone)]
pub struct TranscriptionConfig {
    /// Language hint passed to Whisper, e.g. "de", "en". Empty = auto-detect.
    #[serde(default)]
    pub language: Option<String>,
    /// Whisper task: "transcribe" (keep language) or "translate" (→ English).
    #[serde(default)]
    pub task: WhisperTask,
    /// Post the transcription as a Matrix thread reply to the voice message.
    #[serde(default = "default_true")]
    pub thread_replies: bool,
}

fn default_timeout_secs() -> u64 {
    120
}
fn default_max_file_bytes() -> u64 {
    50 * 1024 * 1024
}
fn default_true() -> bool {
    true
}

impl Default for TranscriptionConfig {
    fn default() -> Self {
        Self {
            language: None,
            task: WhisperTask::default(),
            thread_replies: true,
        }
    }
}

#[derive(Deserialize, Serialize, Clone, Copy, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum WhisperTask {
    #[default]
    Transcribe,
    Translate,
}

impl WhisperTask {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Transcribe => "transcribe",
            Self::Translate => "translate",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcription_defaults_and_task_values() {
        let cfg: TranscriptionConfig = toml::from_str("").unwrap();
        assert_eq!(cfg.task, WhisperTask::Transcribe);
        assert!(cfg.thread_replies);
        assert!(cfg.language.is_none());

        let cfg: TranscriptionConfig =
            toml::from_str("task = \"translate\"\nlanguage = \"de\"").unwrap();
        assert_eq!(cfg.task.as_str(), "translate");
        assert_eq!(cfg.language.as_deref(), Some("de"));

        assert!(toml::from_str::<TranscriptionConfig>("task = \"summarize\"").is_err());
    }

    #[test]
    fn whisper_limits_have_defaults() {
        let cfg: WhisperConfig = toml::from_str("url = \"http://whisper:9000\"").unwrap();
        assert_eq!(cfg.timeout_secs, 120);
        assert_eq!(cfg.max_file_bytes, 50 * 1024 * 1024);
    }
}
