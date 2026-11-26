use anyhow::{bail, Context, Result};
use tokio::process::Command;
use tracing::debug;

/// Convert audio bytes to OGG/Opus suitable for Whisper using FFmpeg.
///
/// Most Matrix voice messages are already OGG/Opus (`audio/ogg; codecs=opus`),
/// so this function is a no-op for them. It re-encodes only when the MIME type
/// indicates something incompatible (e.g. `audio/mp4`, `audio/aac`).
///
/// Returns the bytes to send to the STT service and the filename hint.
pub async fn prepare_audio(raw_bytes: Vec<u8>, mime_type: &str) -> Result<(Vec<u8>, String)> {
    // OGG/Opus: pass through unchanged. Whisper handles it natively.
    if mime_type.contains("ogg") || mime_type.contains("opus") {
        debug!("audio is ogg/opus: passing through unchanged");
        return Ok((raw_bytes, "audio.ogg".to_owned()));
    }

    // Anything else: transcode to WAV via FFmpeg (universally compatible).
    let transcoded = ffmpeg_to_wav(raw_bytes).await?;
    Ok((transcoded, "audio.wav".to_owned()))
}

/// Invoke FFmpeg to transcode `input` bytes → PCM WAV (stdout).
///
/// Uses a pipe for both input and output so no temporary files are created
/// here (tempfile use is in the caller when needed for error recovery).
async fn ffmpeg_to_wav(input: Vec<u8>) -> Result<Vec<u8>> {
    debug!("transcoding audio with ffmpeg");

    let mut child = Command::new("ffmpeg")
        .args([
            "-v",
            "error", // suppress banner / info noise
            "-i",
            "pipe:0", // read from stdin
            "-f",
            "wav", // output format
            "-acodec",
            "pcm_s16le",
            "-ar",
            "16000", // 16 kHz: Whisper's native sample rate
            "-ac",
            "1",      // mono
            "pipe:1", // write to stdout
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .context("failed to spawn ffmpeg: is it installed?")?;

    // Write input bytes to ffmpeg stdin.
    use tokio::io::AsyncWriteExt;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(&input)
            .await
            .context("writing to ffmpeg stdin")?;
    }

    let output = child
        .wait_with_output()
        .await
        .context("waiting for ffmpeg")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("ffmpeg exited with {}: {stderr}", output.status);
    }

    if output.stdout.is_empty() {
        bail!("ffmpeg produced no output");
    }

    debug!("ffmpeg output: {} bytes", output.stdout.len());
    Ok(output.stdout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn ogg_and_opus_pass_through_unchanged() {
        for mime in ["audio/ogg", "audio/ogg; codecs=opus", "audio/opus"] {
            let (bytes, name) = prepare_audio(vec![1, 2, 3], mime).await.unwrap();
            assert_eq!(bytes, [1, 2, 3]);
            assert_eq!(name, "audio.ogg");
        }
    }
}
