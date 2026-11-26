mod audio;
mod config;
mod stt;

use std::sync::Arc;

use anyhow::Result;
use mxbot_common::{
    admin::Dispatch,
    matrix_sdk::{
        self,
        deserialized_responses::EncryptionInfo,
        media::{MediaFormat, MediaRequestParameters},
        ruma::events::{
            relation::Thread,
            room::message::{
                AudioMessageEventContent, MessageType, OriginalSyncRoomMessageEvent, Relation,
                RoomMessageEventContent, RoomMessageEventContentWithoutRelation,
            },
        },
        Client, Room, RoomState,
    },
    settings::Settings,
    Bot,
};
use tracing::{error, info, warn};

use crate::{
    config::{Config, TranscriptionConfig},
    stt::SttClient,
};

#[derive(Clone)]
struct BotState {
    bot: Bot,
    stt: Arc<SttClient>,
    /// Language, task and thread replies, adjustable with `!admin set`.
    settings: Settings<TranscriptionConfig>,
    max_file_bytes: u64,
}

#[tokio::main]
async fn main() -> Result<()> {
    mxbot_common::logging::init("transcribe_bot");

    let config: Config =
        mxbot_common::config::load_toml(&mxbot_common::config::config_path_from_args())?;

    let store_path = mxbot_common::config::store_path_from_env();
    let settings = Settings::load(
        store_path.join("settings.json"),
        config.transcription.clone(),
    )
    .await?;

    let bot = Bot::builder("transcribe-bot", env!("CARGO_PKG_VERSION"))
        .store_path(&store_path)
        .settings(settings.store().clone())
        .admin_help(
            "🎤 I transcribe voice messages in my rooms.\n\n\
             ⚙️ Settings for !admin set:\n\
             🌍 language: e.g. de (null = detect)\n\
             🔁 task: transcribe or translate\n\
             🧵 thread_replies: true or false",
        )
        .start(&config.matrix, &config.security)
        .await?;

    let state = BotState {
        bot: bot.clone(),
        stt: Arc::new(SttClient::new(&config.whisper)),
        settings,
        max_file_bytes: config.whisper.max_file_bytes,
    };

    // Room messages: admin console, then audio transcription.
    bot.client.add_event_handler({
        let state = state.clone();
        move |ev: OriginalSyncRoomMessageEvent,
              room: Room,
              client: Client,
              encryption: Option<EncryptionInfo>| {
            let state = state.clone();
            async move {
                if ev.sender == state.bot.user_id || room.state() != RoomState::Joined {
                    return;
                }
                if state
                    .bot
                    .admin
                    .handle(&room, &ev, encryption.as_ref())
                    .await
                    == Dispatch::Handled
                {
                    return;
                }

                // Voice / audio transcription
                if let MessageType::Audio(ref audio) = ev.content.msgtype {
                    let audio = audio.clone();
                    let event_id = ev.event_id.clone();
                    let relates_to = ev.content.relates_to.clone();
                    tokio::spawn(handle_audio(
                        state, client, room, audio, event_id, relates_to,
                    ));
                }
            }
        }
    });

    info!("Starting sync...");
    bot.initial_sync().await;
    bot.run().await
}

async fn handle_audio(
    state: BotState,
    client: Client,
    room: Room,
    audio: AudioMessageEventContent,
    event_id: matrix_sdk::ruma::OwnedEventId,
    relates_to: Option<Relation<RoomMessageEventContentWithoutRelation>>,
) {
    let sender_info = format!("event={event_id} room={}", room.room_id());
    let settings = state.settings.get();

    let mime_type = audio
        .info
        .as_deref()
        .and_then(|i| i.mimetype.as_deref())
        .unwrap_or("audio/ogg")
        .to_owned();

    // Reject oversized files before downloading.
    if let Some(size) = audio.info.as_deref().and_then(|i| i.size) {
        let size_u64 = u64::from(size);
        if size_u64 > state.max_file_bytes {
            warn!(
                "Audio file too large ({size_u64} bytes > {} limit); {sender_info}",
                state.max_file_bytes
            );
            send_reply(
                &room,
                &event_id,
                &relates_to,
                settings.thread_replies,
                "📦 That audio is too big for me to transcribe.",
            )
            .await;
            return;
        }
    }

    // Download the audio from the Matrix content repository.
    let media_source = audio.source.clone();
    let raw_bytes = match client
        .media()
        .get_media_content(
            &MediaRequestParameters {
                source: media_source,
                format: MediaFormat::File,
            },
            false,
        )
        .await
    {
        Ok(bytes) => bytes,
        Err(e) => {
            error!("Failed to download audio; {sender_info}: {e}");
            send_reply(
                &room,
                &event_id,
                &relates_to,
                settings.thread_replies,
                "📥 I couldn't download that audio. Please send it again.",
            )
            .await;
            return;
        }
    };

    // The declared size above is the sender's claim (and may be missing):
    // check what actually arrived.
    if raw_bytes.len() as u64 > state.max_file_bytes {
        warn!(
            "Downloaded audio too large ({} bytes > {} limit); {sender_info}",
            raw_bytes.len(),
            state.max_file_bytes
        );
        send_reply(
            &room,
            &event_id,
            &relates_to,
            settings.thread_replies,
            "📦 That audio is too big for me to transcribe.",
        )
        .await;
        return;
    }

    info!(
        "Downloaded {} bytes of audio; {sender_info}",
        raw_bytes.len()
    );

    // Transcode if necessary (OGG/Opus passes through unchanged).
    let (audio_bytes, filename) = match audio::prepare_audio(raw_bytes, &mime_type).await {
        Ok(r) => r,
        Err(e) => {
            error!("Audio preparation failed; {sender_info}: {e}");
            send_reply(
                &room,
                &event_id,
                &relates_to,
                settings.thread_replies,
                "🎧 I can't read that audio format.",
            )
            .await;
            return;
        }
    };

    // Send to faster-whisper.
    let result = state
        .stt
        .transcribe(
            audio_bytes,
            &filename,
            settings.language.as_deref(),
            settings.task.as_str(),
        )
        .await;

    let reply = match result {
        Ok(Some(text)) => format!("🎤 Transcription:\n\"{text}\""),
        Ok(None) => "🎤 Transcription:\n🤫 No speech detected.".to_owned(),
        Err(e) => {
            error!("STT request failed; {sender_info}: {e}");
            "⚠️ Transcription failed.\n🔌 The speech service may be down.".to_owned()
        }
    };

    send_reply(
        &room,
        &event_id,
        &relates_to,
        settings.thread_replies,
        &reply,
    )
    .await;
}

/// Send a reply in the room, optionally as a Matrix thread reply.
async fn send_reply(
    room: &Room,
    origin_event_id: &matrix_sdk::ruma::OwnedEventId,
    relates_to: &Option<Relation<RoomMessageEventContentWithoutRelation>>,
    thread_replies: bool,
    text: &str,
) {
    let mut content = RoomMessageEventContent::text_plain(text);

    if thread_replies {
        let thread_root = match relates_to {
            Some(Relation::Thread(t)) => t.event_id.clone(),
            _ => origin_event_id.clone(),
        };
        content.relates_to = Some(Relation::Thread(Thread::reply(
            thread_root,
            origin_event_id.clone(),
        )));
    }

    if let Err(e) = room.send(content).await {
        error!("Failed to send reply: {e}");
    }
}
