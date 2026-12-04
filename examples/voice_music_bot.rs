//! LiveKit ses bağlantısı ve FFmpeg / PCM müzik oynatma örneği.
//!
//! Çalıştırmadan önce ortam değişkenlerini ayarlayın:
//! - `MICUP_TOKEN`: Bot token'ı
//! - `AUDIO_SOURCE`: Yerel dosya yolu veya akış URL'si (örn. `music.mp3`)
//!
//! ```bash
//! MICUP_TOKEN="..." AUDIO_SOURCE="ornek.mp3" cargo run --example voice_music_bot
//! ```

use std::sync::{Arc, Mutex};

use micup::prelude::*;

#[derive(Default)]
struct MusicState {
    active_player: Mutex<Option<PlaybackHandle>>,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt::init();

    let token = std::env::var("MICUP_TOKEN").expect("MICUP_TOKEN ayarlanmalıdır");
    let default_source =
        std::env::var("AUDIO_SOURCE").unwrap_or_else(|_| "https://example.com/stream.mp3".into());
    let music_state = Arc::new(MusicState::default());

    let state_play = Arc::clone(&music_state);
    let state_pause = Arc::clone(&music_state);
    let state_resume = Arc::clone(&music_state);
    let state_stop = Arc::clone(&music_state);
    let state_vol = Arc::clone(&music_state);

    let bot = Bot::from_token(&token)
        .intents(Intents::default_intents())
        .with_identify_flags(GatewayIdentifyFlags::voice_defaults().bits())
        .with_presence("online", "Müzik çalıyor")
        .on_ready(|_, ready| async move {
            println!("Müzik botu hazır: {}", ready.user.username);
        })
        .on_message(move |ctx, msg| {
            let default_source = default_source.clone();
            let state_play = Arc::clone(&state_play);
            let state_pause = Arc::clone(&state_pause);
            let state_resume = Arc::clone(&state_resume);
            let state_stop = Arc::clone(&state_stop);
            let state_vol = Arc::clone(&state_vol);

            async move {
                let Some(guild_id) = msg.guild_id.map(|g| g.get()) else {
                    return;
                };
                let Some(text_channel_id) = msg.channel_id.map(|c| c.get()) else {
                    return;
                };
                let trimmed = msg.content.trim();

                if let Some(rest) = trimmed.strip_prefix("!cal ") {
                    // Örnek kullanım: `!cal <ses_kanal_id> [kaynak_url_veya_dosya]`
                    let mut parts = rest.split_whitespace();
                    let Some(vc_id) = parts.next().and_then(|s| s.parse::<u64>().ok()) else {
                        let _ = ctx
                            .say(text_channel_id, "Kullanım: `!cal <ses_kanal_id> [kaynak]`")
                            .await;
                        return;
                    };
                    let source = parts
                        .next()
                        .map(str::to_string)
                        .unwrap_or_else(|| default_source.clone());

                    match ctx.voice_connect_music(guild_id, vc_id).await {
                        Ok(conn) => {
                            let opts = FfmpegPlayOptions {
                                initial_volume: Some(0.8),
                                ..Default::default()
                            };
                            match conn.play_ffmpeg(&source, opts).await {
                                Ok(handle) => {
                                    *state_play.active_player.lock().unwrap() = Some(handle);
                                    let _ = ctx
                                        .say(text_channel_id, format!("Oynatılıyor: `{source}`"))
                                        .await;
                                }
                                Err(e) => {
                                    let _ = ctx
                                        .say(text_channel_id, format!("FFmpeg hatası: {e}"))
                                        .await;
                                }
                            }
                        }
                        Err(e) => {
                            let _ = ctx
                                .say(text_channel_id, format!("Ses bağlantısı hatası: {e}"))
                                .await;
                        }
                    }
                } else if trimmed == "!duraklat" {
                    let paused = {
                        let guard = state_pause.active_player.lock().unwrap();
                        if let Some(h) = guard.as_ref() {
                            h.pause();
                            true
                        } else {
                            false
                        }
                    };
                    if paused {
                        let _ = ctx.say(text_channel_id, "Oynatma duraklatıldı.").await;
                    }
                } else if trimmed == "!devam" {
                    let resumed = {
                        let guard = state_resume.active_player.lock().unwrap();
                        if let Some(h) = guard.as_ref() {
                            h.resume();
                            true
                        } else {
                            false
                        }
                    };
                    if resumed {
                        let _ = ctx.say(text_channel_id, "Oynatma devam ediyor.").await;
                    }
                } else if let Some(vol_str) = trimmed.strip_prefix("!ses ") {
                    if let Ok(vol) = vol_str.trim().parse::<f32>() {
                        let applied_vol = {
                            let guard = state_vol.active_player.lock().unwrap();
                            guard.as_ref().map(|h| {
                                h.set_volume(vol.clamp(0.0, 2.0));
                                h.volume()
                            })
                        };
                        if let Some(v) = applied_vol {
                            let _ = ctx
                                .say(
                                    text_channel_id,
                                    format!("Ses seviyesi ayarlandı: {:.0}%", v * 100.0),
                                )
                                .await;
                        }
                    }
                } else if trimmed == "!ayril" {
                    let stopped_handle = state_stop.active_player.lock().unwrap().take();
                    if let Some(h) = stopped_handle {
                        h.stop();
                    }
                    if let Ok(mgr) = ctx.voice() {
                        let _ = mgr.leave_guild(guild_id).await;
                    }
                    let _ = ctx.say(text_channel_id, "Ses kanalından ayrılındı.").await;
                }
            }
        });

    bot.run().await?;
    Ok(())
}
