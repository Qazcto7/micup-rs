# micup-rs

Micup.gg ve Fluxer platformu için resmi olmayan, Micup API ve CDN mimarisine özel geliştirilmiş modern, asenkron ve eksiksiz Rust kütüphanesi.

Hem hızlı geliştirme (vibe coding) yapanlar için tek satırda çalışan fonksiyon zincirleri ve makrolar (`embed!`, `button!`), hem de yapısal mimari kuranlar için `EventHandler` trait'i, tür güvenli olaylar (`Event`), zengin `Context` ve detaylı REST/Gateway API'si sunar.

---

## 1. Vibe Coding: Sıfır Boilerplate Bot

Karmaşık şablonlar olmadan, tek bir zincirle bot kurulumu:

```rust
use micup::prelude::*;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    Bot::from_token("MICUP_BOT_TOKEN")
        .with_presence("online", "micup-rs ile aktif")
        .on_ready(|_, ready| async move {
            println!("Bot baglandi: {}", ready.user.username);
        })
        .on_message(|ctx, msg| async move {
            if msg.content == "!ping" {
                if let Some(ch) = msg.channel_id {
                    let _ = ctx.say(ch.get(), "Pong!").await;
                }
            } else if msg.content == "!yardim" {
                if let Some(ch) = msg.channel_id {
                    let e = embed! {
                        title: "Yardim Menusu",
                        description: "micup-rs ile bot gelistirme ornegi",
                        color: 0x7c5cff,
                        fields: [
                            ("!ping", "Gecikme testi", true),
                            ("!sahne", "3B ses odasina TV panosu kurar", true),
                        ],
                    };
                    let _ = ctx.send_embed(ch.get(), e).await;
                }
            }
        })
        .on_command("ping", |ctx, i| async move {
            let _ = ctx.reply(&i, "Pong!").await;
        })
        .on_button("btn_ornek", |ctx, i| async move {
            let _ = ctx.reply_ephemeral(&i, "Butona tikladiniz.").await;
        })
        .run()
        .await?;

    Ok(())
}
```

---

## 2. Yapısal ve Modüler Mimari (EventHandler Trait)

Büyük ve sürdürülebilir projeler için `EventHandler` trait'i ile modüler mimari:

```rust
use micup::prelude::*;

struct MyBot;

impl EventHandler for MyBot {
    fn on_ready<'a>(&'a self, _ctx: Context, ready: ReadyEvent) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            println!("Bot cevrimici: {} (Oturum: {})", ready.user.username, ready.session_id);
        })
    }

    fn on_message<'a>(&'a self, ctx: Context, msg: Message) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            if msg.content == "!selam" {
                if let Some(ch) = msg.channel_id {
                    let _ = ctx.say(ch.get(), "Aleykum selam!").await;
                }
            }
        })
    }

    fn on_interaction<'a>(&'a self, ctx: Context, interaction: Interaction) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let _ = ctx.reply_ephemeral(&interaction, "Etkilesim alindi.").await;
        })
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    Bot::from_token("MICUP_BOT_TOKEN")
        .intents(Intents::default_intents() | Intents::GUILD_VOICE_STATES)
        .handler(MyBot)
        .run()
        .await?;

    Ok(())
}
```

---

## Çözülen Micup / Fluxer Sorunları ve Özel Sistemler

1. **3B Oda Sahnesi Desteği (`stage.rs`):**
   - Sesli kanal 3B odasında botun sunucu NPC karakteri (`host`) olarak durması.
   - TV'de Neon, Tahta ve Sade stil panolar (`StageBoard`), skor tabloları ve video (`StageVideo`) oynatımı.
   - TV panosuna interaktif mesaj butonları bağlama ve tıklama etkileşimlerini karşılama.
   - Odadaki herkese tek seferlik anlar (konfeti, spot ışığı, karakter hareketi) gönderme (`VoiceRoomEffect`).
   - `ctx.set_stage_board(...)`, `ctx.stage_confetti(...)`, `ctx.stage_spotlight(...)` kısayolları.

2. **Micup İzin Bitleri (`permissions.rs`):**
   - Micup'a özgü `MANAGE_ROOM_STAGE` (`1 << 62`), `PIN_MESSAGES` (`1 << 51`), `BYPASS_SLOWMODE` (`1 << 52`), `UPDATE_RTC_REGION` (`1 << 53`) ve `VIEW_CHANNEL_MEMBERS` (`1 << 54`) izin bitleri.
   - Bot davet bağlantısı oluşturma (`Permissions::bot_invite_url`).

3. **Gelişmiş Gateway ve Dayanıklılık (`gateway.rs`):**
   - Otomatik `Resume (op 6)` ve `session_id` / `last_seq` takibi ile kesintisiz yeniden bağlanma.
   - Heartbeat ACK takibi ile zombi bağlantı tespiti ve otomatik soket yenileme.
   - `Opcode 7 (Reconnect)` ve `Opcode 9 (Invalid Session)` akıllı kurtarma.
   - Tür güvenli Gateway Olay Ayrıştırması (`shard.run_typed` & `Event` enum): `MessageCreate`, `InteractionCreate`, `VoiceStateUpdate`, `VoiceServerUpdate` vb.

4. **Tam Ses, LiveKit WebRTC ve Müzik Yayını Desteği (`voice.rs` & Opcode 4):**
   - Botun ses kanalına bağlanması, kamerasını açması (`self_video: true`) ve **LiveKit WebRTC** odasına gerçek zamanlı 48 kHz stereo ses yayınlaması (`NativeAudioSource` + `LocalAudioTrack`).
   - `ctx.voice_connect(...)`, `ctx.voice_connect_music(...)`, `ctx.voice_disconnect(...)`, `conn.play_ffmpeg(...)` (pause/resume/stop/seek/ses seviyesi) ve `conn.play_pcm_reader(...)` ile çoklu ses oturumu (`connection_id`) yönetimi.
   - `VOICE_STATE_UPDATE`, `VOICE_SERVER_UPDATE` (JWT `video.room` korelasyonu + `https://` -> `wss://` normalleştirmesi) ve `GATEWAY_ERROR` (`op 12`) otomatik eşleştirme.
   - Ayrıca bkz: [examples/voice_music_bot.rs](examples/voice_music_bot.rs).

5. **Otomatik Hız Sınırı Koruması (429 Rate-Limit Retry):**
   - API'den `429 Too Many Requests` yanıtı alındığında `Retry-After` süresi kadar asenkron bekleyip isteği otomatik olarak baştan dener (`with_max_retries`).

6. **Doğru Medya CDN ve İmzalı Ek Dosya Kontrolü (`cdn.rs`):** 
   - Standart kütüphaneler kırık `cdn.discordapp.com` linkleri üretir.
   - `micup-rs`, avatar, banner, sunucu ikonu, çıkartma (`.webp` / `?animated=true` / `.gif`) ve emojileri doğrudan `https://media.micup.gg` üzerinden sağlar.
   - 6 varsayılan Micup avatarı (`id % 6` -> `0-5.png`) ve özel avatar formatları (`.png`, `.gif`).
   - İmzalı ek dosya bağlantılarının 24 saatlik geçerliliğini denetleyen `is_attachment_url_expired`.

7. **Toleranslı Guild ve Model Çözümleme (`models.rs`):**
   - Micup API'sinde `preferred_locale`, takviye çubuğu veya bazı opsiyonel alanlar `null` döner veya hiç gönderilmez; `GUILD_CREATE` iç içe `properties` alanı ve `GUILD_ROLE_CREATE/UPDATE` iç içe `role` yükleri otomatik normalize edilir.
   - `micup-rs`, bu alanları otomatik olarak varsayılan değerlere eşler.

8. **Bileşen, Komut ve Embed Sanitasyonu:**
   - Butonlarda `disabled: false` gönderilmesini engelleyerek, alt komutlarda (`SubCommand`/`SubCommandGroup`) `required: false` alanını atlayarak API `Invalid form body` / `strictObject` hatalarını önler.
   - 1024 karakter embed alan sınırını, çoklu byte Türkçe karakter uzunluklarını ve boş alanları güvenli biçimde sanitasyon yapar.
   - Modallar, Select Menü (`ComponentType::StringSelect`), Otomatik Tamamlama (`on_autocomplete`) ve önek bazlı butonlar (`on_button_prefix`) tam desteklidir.

---

## Desteklenen API Uç Noktaları

- **3B Oda Sahnesi ve Koltuklar:** `get_voice_room_stage()`, `set_voice_room_stage()`, `clear_voice_room_stage()`, `send_voice_room_effect()` (`Confetti`, `Spotlight`, `HostEmote`, `Light`), `get_voice_room_seats()`
- **Keşif, Uygulama ve Gateway:** `get_discovery()` (`/.well-known/fluxer`), `get_gateway_bot()` (`/gateway/bot`), `get_current_application()`, `get_public_application()`, `get_guild_discovery()`
- **Mesajlar:** `send_message()`, `send_message_with_files()`, `get_message()`, `get_channel_messages()`, `edit_message()`, `edit_message_payload()`, `delete_message()`, `bulk_delete_messages()`, `bulk_delete_messages_with_reason()`
- **Webhook'lar:** `execute_webhook()`, `get_channel_webhooks()`, `create_webhook()`, `delete_webhook()`
- **Kanallar, İzinler, Thread'ler ve Roller:** `get_channel()`, `create_channel_with_options()`, `edit_channel()`, `delete_channel()`, `edit_channel_permissions()`, `delete_channel_permission()`, `create_thread_from_message()`, `create_thread()`, `join_thread()`, `leave_thread()`, `create_channel_invite()`, `create_role()`, `edit_role()`, `edit_role_positions()`, `delete_role()`
- **Emojiler ve Çıkartmalar (Stickers):** `get_guild_emojis()`, `get_guild_emoji()`, `create_guild_emoji()`, `edit_guild_emoji()`, `delete_guild_emoji()`, `get_guild_stickers()`, `create_guild_sticker()`, `create_guild_sticker_bytes()`, `edit_guild_sticker()`, `delete_guild_sticker()`
- **Tepkiler ve Sabitleme:** `create_reaction()`, `delete_own_reaction()`, `delete_user_reaction()`, `get_reactions()`, `pin_message()`, `unpin_message()`, `get_pinned_messages()`
- **Kullanıcılar ve Profil:** `current_user()`, `get_user()`, `get_user_profile()`, `edit_current_user()`, `edit_current_member()`
- **Sunucular ve Üyeler:** `get_guild()`, `edit_guild()`, `leave_guild()`, `get_guild_channels()`, `get_guild_roles()`, `create_channel()`, `get_member()`, `get_guild_members()`, `search_guild_members()`, `edit_member()`
- **Moderasyon ve Denetim:** `kick()`, `ban()`, `ban_with_options()`, `unban()`, `get_ban()`, `get_bans()`, `set_timeout()`, `add_role()`, `remove_role()`, `get_audit_logs()`, `get_audit_logs_filtered()`, `get_guild_invites()`, `get_invite()`, `delete_invite()`
- **Slash Komutları ve Etkileşimler:** `get_global_commands()`, `set_global_commands()`, `create_global_command()`, `edit_global_command()`, `delete_global_command()`, `get_guild_commands()`, `set_guild_commands()`, `create_guild_command()`, `edit_guild_command()`, `delete_guild_command()`, `create_interaction_response()`, `get_original_interaction_response()`, `edit_original_interaction_response()`, `delete_original_interaction_response()`, `create_followup_message()`, `edit_followup_message()`, `delete_followup_message()`

---

## Lisans

MIT OR Apache-2.0
