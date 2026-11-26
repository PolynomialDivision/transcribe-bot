use std::time::Duration;

use anyhow::{bail, Context, Result};
use reqwest::multipart;
use serde::Deserialize;
use tracing::{debug, warn};

use crate::config::WhisperConfig;

#[derive(Deserialize)]
struct AsrResponse {
    text: Option<String>,
}

/// Thin HTTP client for the faster-whisper ASR service.
///
/// The service contract: POST /asr with a multipart `file` field.
/// Response: `{"text": "..."}`.  An empty `text` field means the audio
/// contained no recognisable speech.
pub struct SttClient {
    http: reqwest::Client,
    asr_url: String,
}

impl SttClient {
    pub fn new(cfg: &WhisperConfig) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(cfg.timeout_secs))
            .build()
            .expect("failed to build HTTP client");
        let asr_url = format!("{}/asr", cfg.url.trim_end_matches('/'));
        Self { http, asr_url }
    }

    /// Send `audio_bytes` to the ASR service and return the transcribed text.
    ///
    /// `filename` is the name sent in the multipart form. The server uses
    /// it to infer the audio format.  `language` and `task` are query params
    /// supported by faster-whisper-server.
    pub async fn transcribe(
        &self,
        audio_bytes: Vec<u8>,
        filename: &str,
        language: Option<&str>,
        task: &str,
    ) -> Result<Option<String>> {
        let part = multipart::Part::bytes(audio_bytes)
            .file_name(filename.to_owned())
            .mime_str("audio/ogg")?;
        let form = multipart::Form::new().part("audio_file", part);

        let url = asr_request_url(&self.asr_url, task, language)?;

        debug!(url = %url, task, "sending ASR request");

        let resp = self
            .http
            .post(&url)
            .multipart(form)
            .send()
            .await
            .context("ASR HTTP request failed")?;

        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            bail!("ASR service returned {status}: {body}");
        }

        let body = resp.text().await.context("reading ASR response body")?;

        Ok(parse_asr_body(&body))
    }
}

/// faster-whisper-server reads `task`, `output` and `language` as query
/// parameters; they are percent-encoded because admins can set the
/// language at runtime.
fn asr_request_url(asr_url: &str, task: &str, language: Option<&str>) -> Result<String> {
    let mut url = reqwest::Url::parse(asr_url).context("invalid whisper URL")?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("task", task)
            .append_pair("output", "json");
        if let Some(language) = language {
            query.append_pair("language", language);
        }
    }
    Ok(url.into())
}

/// The transcription from an ASR response: JSON `{"text": …}`, or (as some
/// deployments do) bare text. `None` when no speech was recognised.
fn parse_asr_body(body: &str) -> Option<String> {
    let text = match serde_json::from_str::<AsrResponse>(body) {
        Ok(response) => response.text,
        Err(e) => {
            warn!("ASR response is not valid JSON ({e}); treating as plain text");
            Some(body.to_owned())
        }
    };
    text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_url_encodes_parameters() {
        assert_eq!(
            asr_request_url("http://whisper:9000/asr", "transcribe", Some("de")).unwrap(),
            "http://whisper:9000/asr?task=transcribe&output=json&language=de"
        );
        assert_eq!(
            asr_request_url("http://whisper:9000/asr", "translate", None).unwrap(),
            "http://whisper:9000/asr?task=translate&output=json"
        );
        // A language can't smuggle in extra parameters.
        assert!(
            asr_request_url("http://w/asr", "transcribe", Some("de&task=x"))
                .unwrap()
                .ends_with("language=de%26task%3Dx")
        );
    }

    #[test]
    fn asr_bodies_are_parsed_leniently() {
        assert_eq!(
            parse_asr_body(r#"{"text": " Hallo "}"#).as_deref(),
            Some("Hallo")
        );
        assert_eq!(parse_asr_body(r#"{"text": "  "}"#), None);
        assert_eq!(parse_asr_body(r#"{}"#), None);
        assert_eq!(
            parse_asr_body("plain words\n").as_deref(),
            Some("plain words")
        );
        assert_eq!(parse_asr_body("   "), None);
    }
}
