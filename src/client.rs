use base64::Engine as _;
use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, RETRY_AFTER, USER_AGENT};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::commands::{Command, CreateCommand};
use crate::components::Component;
use crate::embed::Embed;
use crate::error::MicupError;
use crate::models::constants::API_BASE;
use crate::models::{
    ApplicationInfo, AuditLog, Ban, Channel, Emoji, FluxerDiscovery, GatewayBotInfo, Guild,
    GuildDiscoveryStatus, Id, Invite, Member, Message, Role, Sticker, User, UserProfile, Webhook,
};
use crate::permissions::Permissions;
use crate::stage::{
    SetVoiceRoomStage, VoiceRoomEffect, VoiceRoomSeatsResponse, VoiceRoomStage,
    VoiceRoomStageResponse,
};

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub type RestClient = Client;
pub type MicupClient = Client;
pub type Error = MicupError;

#[derive(Clone)]
pub struct Client {
    token: String,
    http: reqwest::Client,
    base_url: String,
    max_retries: u32,
    rate_limits: Arc<Mutex<HashMap<String, Instant>>>,
}

impl Client {
    pub fn new(token: impl Into<String>) -> Result<Self, MicupError> {
        let token = token.into();
        let mut headers = HeaderMap::new();
        let auth_val = format!("Bot {token}");
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&auth_val).map_err(|e| MicupError::Other(e.to_string()))?,
        );
        headers.insert(
            USER_AGENT,
            HeaderValue::from_static(concat!("micup-rs/", env!("CARGO_PKG_VERSION"))),
        );

        let http = reqwest::Client::builder()
            .default_headers(headers)
            .tcp_nodelay(true)
            .pool_idle_timeout(Duration::from_secs(60))
            .timeout(Duration::from_secs(15))
            .build()?;

        Ok(Self {
            token,
            http,
            base_url: API_BASE.to_string(),
            max_retries: 3,
            rate_limits: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// Hız sınırı (429 Rate Limit) durumunda otomatik tekrar deneme sayısını ayarlar.
    pub fn with_max_retries(mut self, retries: u32) -> Self {
        self.max_retries = retries;
        self
    }

    /// API temel URL adresini özelleştirir (ör. `https://micup.gg/api/v9`).
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self
    }

    /// Yapılandırılmış API temel URL adresini döner.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Hız sınırı durumunda yapılandırılmış maksimum tekrar deneme sayısını döner.
    pub fn max_retries(&self) -> u32 {
        self.max_retries
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    // =========================================================================
    // Keşif ve Ağ Geçidi Bilgisi (Discovery & Gateway Info)
    // =========================================================================

    /// Micup platform keşif yapılandırmasını getirir (`GET /.well-known/fluxer`).
    pub async fn get_discovery(&self) -> Result<FluxerDiscovery, MicupError> {
        let resp = self
            .execute_with_retry(|| self.http.get("https://micup.gg/.well-known/fluxer"))
            .await?;
        Self::handle_response(resp).await
    }

    /// Bot için önerilen ağ geçidi adresini ve shard limitlerini çeker (`GET /gateway/bot`).
    pub async fn get_gateway_bot(&self) -> Result<GatewayBotInfo, MicupError> {
        self.get("/gateway/bot").await
    }

    /// Kimliği doğrulanmış botun uygulama bilgisini ve intent bayraklarını getirir (`GET /applications/@me`).
    pub async fn get_current_application(&self) -> Result<ApplicationInfo, MicupError> {
        self.get("/applications/@me").await
    }

    /// Herkese açık uygulama metadata bilgisini (bot afişi, açıklama vb.) getirir (`GET /oauth2/applications/{id}/public`).
    pub async fn get_public_application(&self, app_id: u64) -> Result<ApplicationInfo, MicupError> {
        self.get(&format!("/oauth2/applications/{app_id}/public"))
            .await
    }

    /// Sunucu keşif yapılandırmasını getirir (`GET /guilds/{id}/discovery`).
    pub async fn get_guild_discovery(
        &self,
        guild_id: u64,
    ) -> Result<GuildDiscoveryStatus, MicupError> {
        self.get(&format!("/guilds/{guild_id}/discovery")).await
    }

    // =========================================================================
    // Kullanıcılar (Users)
    // =========================================================================

    /// Mevcut bot kullanıcısını getirir (`GET /users/@me`).
    pub async fn current_user(&self) -> Result<User, MicupError> {
        self.get("/users/@me").await
    }

    /// Kullanıcı profili getirir (`GET /users/{id}`).
    pub async fn get_user(&self, user_id: u64) -> Result<User, MicupError> {
        self.get(&format!("/users/{user_id}")).await
    }

    /// Kullanıcının tam profil bilgilerini (biyografi, afiş, rozetler vb.) getirir (`GET /users/{id}/profile`).
    pub async fn get_user_profile(
        &self,
        user_id: u64,
        guild_id: Option<u64>,
    ) -> Result<UserProfile, MicupError> {
        let path = match guild_id {
            Some(gid) => format!("/users/{user_id}/profile?guild_id={gid}"),
            None => format!("/users/{user_id}/profile"),
        };
        self.get(&path).await
    }

    /// Botun kendi profilini (kullanıcı adı, avatar, afiş) günceller (`PATCH /users/@me`).
    ///
    /// Micup kuralı: Bot adını saatte en fazla iki kez değiştirebilir.
    pub async fn edit_current_user(
        &self,
        username: Option<&str>,
        avatar: Option<&str>,
        banner: Option<&str>,
    ) -> Result<User, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            username: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            avatar: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            banner: Option<&'a str>,
        }
        self.patch(
            "/users/@me",
            &Payload {
                username,
                avatar,
                banner,
            },
        )
        .await
    }

    // =========================================================================
    // Sunucular (Guilds) ve Kanallar
    // =========================================================================

    /// Bir sunucunun detaylı bilgilerini çeker (`GET /guilds/{id}`).
    pub async fn get_guild(&self, guild_id: u64) -> Result<Guild, MicupError> {
        self.get(&format!("/guilds/{guild_id}")).await
    }

    /// Sunucu ayarlarını günceller (`PATCH /guilds/{id}`).
    pub async fn edit_guild(
        &self,
        guild_id: u64,
        patch: &Value,
        reason: Option<&str>,
    ) -> Result<Guild, MicupError> {
        self.request_json_with_reason(
            reqwest::Method::PATCH,
            &format!("/guilds/{guild_id}"),
            Some(patch),
            reason,
        )
        .await
    }

    /// Botun belirtilen sunucudan ayrılmasını sağlar (`DELETE /users/@me/guilds/{id}`).
    pub async fn leave_guild(&self, guild_id: u64) -> Result<(), MicupError> {
        self.delete(&format!("/users/@me/guilds/{guild_id}")).await
    }

    /// Sunucudaki kanalları listeler (`GET /guilds/{id}/channels`).
    pub async fn get_guild_channels(&self, guild_id: u64) -> Result<Vec<Channel>, MicupError> {
        self.get(&format!("/guilds/{guild_id}/channels")).await
    }

    /// Belirtilen kanalı getirir (`GET /channels/{id}`).
    pub async fn get_channel(&self, channel_id: u64) -> Result<Channel, MicupError> {
        self.get(&format!("/channels/{channel_id}")).await
    }

    /// Kanalı siler (`DELETE /channels/{id}`).
    pub async fn delete_channel(&self, channel_id: u64) -> Result<Channel, MicupError> {
        self.delete_json(&format!("/channels/{channel_id}")).await
    }

    /// Kanalı neden belirterek siler (`DELETE /channels/{id}`).
    pub async fn delete_channel_with_reason(
        &self,
        channel_id: u64,
        reason: Option<&str>,
    ) -> Result<Channel, MicupError> {
        self.request_json_with_reason::<Value, _>(
            reqwest::Method::DELETE,
            &format!("/channels/{channel_id}"),
            None,
            reason,
        )
        .await
    }

    /// Kanalı günceller (`PATCH /channels/{id}`).
    pub async fn edit_channel(
        &self,
        channel_id: u64,
        patch: &Value,
        reason: Option<&str>,
    ) -> Result<Channel, MicupError> {
        self.request_json_with_reason(
            reqwest::Method::PATCH,
            &format!("/channels/{channel_id}"),
            Some(patch),
            reason,
        )
        .await
    }

    /// Kanal veya kategori üzerinde rol/üye izin geçersiz kılması ayarlar (`PUT /channels/{id}/permissions/{overwrite_id}`).
    pub async fn edit_channel_permissions(
        &self,
        channel_id: u64,
        overwrite_id: u64,
        overwrite_type: u8,
        allow: Permissions,
        deny: Permissions,
        reason: Option<&str>,
    ) -> Result<(), MicupError> {
        #[derive(Serialize)]
        struct OverwritePayload {
            #[serde(rename = "type")]
            kind: u8,
            allow: String,
            deny: String,
        }
        let body = OverwritePayload {
            kind: overwrite_type,
            allow: allow.bits().to_string(),
            deny: deny.bits().to_string(),
        };
        self.request_empty_with_reason(
            reqwest::Method::PUT,
            &format!("/channels/{channel_id}/permissions/{overwrite_id}"),
            Some(&body),
            reason,
        )
        .await
    }

    /// Kanaldaki bir izin geçersiz kılmasını siler (`DELETE /channels/{id}/permissions/{overwrite_id}`).
    pub async fn delete_channel_permission(
        &self,
        channel_id: u64,
        overwrite_id: u64,
        reason: Option<&str>,
    ) -> Result<(), MicupError> {
        self.delete_with_reason(
            &format!("/channels/{channel_id}/permissions/{overwrite_id}"),
            reason,
        )
        .await
    }

    /// Yeni kanal oluşturur; link (`type: 998`, `url`), izinler vb. tüm seçenekleri kabul eder (`POST /guilds/{id}/channels`).
    pub async fn create_channel_with_options(
        &self,
        guild_id: u64,
        payload: &Value,
        reason: Option<&str>,
    ) -> Result<Channel, MicupError> {
        self.request_json_with_reason(
            reqwest::Method::POST,
            &format!("/guilds/{guild_id}/channels"),
            Some(payload),
            reason,
        )
        .await
    }

    /// Mesajdan alt başlık (thread) oluşturur (`POST /channels/{id}/messages/{message_id}/threads`).
    pub async fn create_thread_from_message(
        &self,
        channel_id: u64,
        message_id: u64,
        name: &str,
        auto_archive_duration: Option<u32>,
    ) -> Result<Channel, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            name: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            auto_archive_duration: Option<u32>,
        }
        self.post(
            &format!("/channels/{channel_id}/messages/{message_id}/threads"),
            &Payload {
                name,
                auto_archive_duration,
            },
        )
        .await
    }

    /// Mesaja bağlı olmadan alt başlık (thread) oluşturur (`POST /channels/{id}/threads`).
    pub async fn create_thread(
        &self,
        channel_id: u64,
        name: &str,
        kind: u64,
        auto_archive_duration: Option<u32>,
        invitable: Option<bool>,
    ) -> Result<Channel, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            name: &'a str,
            #[serde(rename = "type")]
            kind: u64,
            #[serde(skip_serializing_if = "Option::is_none")]
            auto_archive_duration: Option<u32>,
            #[serde(skip_serializing_if = "Option::is_none")]
            invitable: Option<bool>,
        }
        self.post(
            &format!("/channels/{channel_id}/threads"),
            &Payload {
                name,
                kind,
                auto_archive_duration,
                invitable,
            },
        )
        .await
    }

    /// Botu bir alt başlığa (thread) dahil eder (`PUT /channels/{id}/thread-members/@me`).
    pub async fn join_thread(&self, channel_id: u64) -> Result<(), MicupError> {
        self.put_empty(&format!("/channels/{channel_id}/thread-members/@me"))
            .await
    }

    /// Botu bir alt başlıktan çıkarır (`DELETE /channels/{id}/thread-members/@me`).
    pub async fn leave_thread(&self, channel_id: u64) -> Result<(), MicupError> {
        self.delete(&format!("/channels/{channel_id}/thread-members/@me"))
            .await
    }

    /// Kanala özel davet oluşturur (`POST /channels/{id}/invites`).
    pub async fn create_channel_invite(
        &self,
        channel_id: u64,
        max_age_seconds: Option<u64>,
        max_uses: Option<u64>,
    ) -> Result<Invite, MicupError> {
        #[derive(Serialize)]
        struct InvitePayload {
            #[serde(skip_serializing_if = "Option::is_none")]
            max_age: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            max_uses: Option<u64>,
        }
        self.post(
            &format!("/channels/{channel_id}/invites"),
            &InvitePayload {
                max_age: max_age_seconds,
                max_uses,
            },
        )
        .await
    }

    /// Yeni kanal oluşturur (`POST /guilds/{id}/channels`).
    pub async fn create_channel(
        &self,
        guild_id: u64,
        name: &str,
        kind: u64, // 0: Text, 2: Voice, 4: Category
        parent_id: Option<u64>,
    ) -> Result<Channel, MicupError> {
        #[derive(Serialize)]
        struct CreateChannelPayload<'a> {
            name: &'a str,
            #[serde(rename = "type")]
            kind: u64,
            #[serde(skip_serializing_if = "Option::is_none")]
            parent_id: Option<Id>,
        }
        let p = CreateChannelPayload {
            name,
            kind,
            parent_id: parent_id.map(Id),
        };
        self.post(&format!("/guilds/{guild_id}/channels"), &p).await
    }

    // =========================================================================
    // Roller (Roles)
    // =========================================================================

    /// Sunucudaki rolleri listeler (`GET /guilds/{id}/roles`).
    pub async fn get_guild_roles(&self, guild_id: u64) -> Result<Vec<Role>, MicupError> {
        self.get(&format!("/guilds/{guild_id}/roles")).await
    }

    /// Sunucuda yeni rol oluşturur (`POST /guilds/{id}/roles`).
    pub async fn create_role(
        &self,
        guild_id: u64,
        name: &str,
        color: Option<u64>,
        hoist: bool,
        mentionable: bool,
    ) -> Result<Role, MicupError> {
        #[derive(Serialize)]
        struct CreateRolePayload<'a> {
            name: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            color: Option<u64>,
            hoist: bool,
            mentionable: bool,
        }
        self.post(
            &format!("/guilds/{guild_id}/roles"),
            &CreateRolePayload {
                name,
                color,
                hoist,
                mentionable,
            },
        )
        .await
    }

    /// Sunucudan rol siler (`DELETE /guilds/{id}/roles/{role_id}`).
    pub async fn delete_role(&self, guild_id: u64, role_id: u64) -> Result<(), MicupError> {
        self.delete(&format!("/guilds/{guild_id}/roles/{role_id}"))
            .await
    }

    /// Gelişmiş seçeneklerle (izin bitleri, simge, Unicode emoji vb.) rol oluşturur (`POST /guilds/{id}/roles`).
    pub async fn create_role_with_options(
        &self,
        guild_id: u64,
        payload: &Value,
        reason: Option<&str>,
    ) -> Result<Role, MicupError> {
        self.request_json_with_reason(
            reqwest::Method::POST,
            &format!("/guilds/{guild_id}/roles"),
            Some(payload),
            reason,
        )
        .await
    }

    /// Rolü günceller (`PATCH /guilds/{id}/roles/{role_id}`).
    pub async fn edit_role(
        &self,
        guild_id: u64,
        role_id: u64,
        patch: &Value,
        reason: Option<&str>,
    ) -> Result<Role, MicupError> {
        self.request_json_with_reason(
            reqwest::Method::PATCH,
            &format!("/guilds/{guild_id}/roles/{role_id}"),
            Some(patch),
            reason,
        )
        .await
    }

    /// Rol sıralamalarını günceller (`PATCH /guilds/{id}/roles`).
    pub async fn edit_role_positions(
        &self,
        guild_id: u64,
        positions: &[(u64, i64)],
        reason: Option<&str>,
    ) -> Result<Vec<Role>, MicupError> {
        #[derive(Serialize)]
        struct RolePosition {
            id: Id,
            position: i64,
        }
        let body: Vec<RolePosition> = positions
            .iter()
            .map(|&(id, position)| RolePosition {
                id: Id(id),
                position,
            })
            .collect();
        self.request_json_with_reason(
            reqwest::Method::PATCH,
            &format!("/guilds/{guild_id}/roles"),
            Some(&body),
            reason,
        )
        .await
    }

    // =========================================================================
    // İfade Öğeleri: Emojiler & Çıkartmalar (Emojis & Stickers)
    // =========================================================================

    /// Sunucu emojilerini listeler (`GET /guilds/{id}/emojis`).
    pub async fn get_guild_emojis(&self, guild_id: u64) -> Result<Vec<Emoji>, MicupError> {
        self.get(&format!("/guilds/{guild_id}/emojis")).await
    }

    /// Sunucudan belirli bir emojiyi çeker (`GET /guilds/{id}/emojis/{emoji_id}`).
    pub async fn get_guild_emoji(&self, guild_id: u64, emoji_id: u64) -> Result<Emoji, MicupError> {
        self.get(&format!("/guilds/{guild_id}/emojis/{emoji_id}"))
            .await
    }

    /// Yeni sunucu emojisi oluşturur (`POST /guilds/{id}/emojis`).
    ///
    /// `image_data_uri`: `"data:image/png;base64,..."` formatında Base64 data URI.
    pub async fn create_guild_emoji(
        &self,
        guild_id: u64,
        name: &str,
        image_data_uri: &str,
        reason: Option<&str>,
    ) -> Result<Emoji, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            name: &'a str,
            image: &'a str,
        }
        self.request_json_with_reason(
            reqwest::Method::POST,
            &format!("/guilds/{guild_id}/emojis"),
            Some(&Payload {
                name,
                image: image_data_uri,
            }),
            reason,
        )
        .await
    }

    /// Sunucu emojisinin adını günceller (`PATCH /guilds/{id}/emojis/{emoji_id}`).
    pub async fn edit_guild_emoji(
        &self,
        guild_id: u64,
        emoji_id: u64,
        name: &str,
        reason: Option<&str>,
    ) -> Result<Emoji, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            name: &'a str,
        }
        self.request_json_with_reason(
            reqwest::Method::PATCH,
            &format!("/guilds/{guild_id}/emojis/{emoji_id}"),
            Some(&Payload { name }),
            reason,
        )
        .await
    }

    /// Sunucudan emoji siler (`DELETE /guilds/{id}/emojis/{emoji_id}`).
    pub async fn delete_guild_emoji(&self, guild_id: u64, emoji_id: u64) -> Result<(), MicupError> {
        self.delete(&format!("/guilds/{guild_id}/emojis/{emoji_id}"))
            .await
    }

    /// Sunucu çıkartmalarını (stickers) listeler (`GET /guilds/{id}/stickers`).
    pub async fn get_guild_stickers(&self, guild_id: u64) -> Result<Vec<Sticker>, MicupError> {
        self.get(&format!("/guilds/{guild_id}/stickers")).await
    }

    /// Belirli bir sunucu çıkartmasını getirir (`GET /guilds/{id}/stickers/{sticker_id}`).
    pub async fn get_guild_sticker(
        &self,
        guild_id: u64,
        sticker_id: u64,
    ) -> Result<Sticker, MicupError> {
        self.get(&format!("/guilds/{guild_id}/stickers/{sticker_id}"))
            .await
    }

    /// Micup JSON biçimiyle sunucu çıkartması oluşturur (`POST /guilds/{id}/stickers`).
    ///
    /// Not: Micup çıkartma oluştururken Discord gibi `multipart/form-data` değil,
    /// `image` alanında `data:<mime>;base64,...` içeren JSON bekler (`GuildStickerCreateRequest`).
    pub async fn create_guild_sticker(
        &self,
        guild_id: u64,
        name: &str,
        description: Option<&str>,
        tags: &[String],
        image_data_uri: &str,
        reason: Option<&str>,
    ) -> Result<Sticker, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            name: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            description: Option<&'a str>,
            tags: &'a [String],
            image: &'a str,
        }
        self.request_json_with_reason(
            reqwest::Method::POST,
            &format!("/guilds/{guild_id}/stickers"),
            Some(&Payload {
                name,
                description,
                tags,
                image: image_data_uri,
            }),
            reason,
        )
        .await
    }

    /// Ham görsel baytlarını (`png`, `gif`, `webp`, `apng`) Base64 data URI'sine çevirip çıkartma oluşturur.
    #[allow(clippy::too_many_arguments)]
    pub async fn create_guild_sticker_bytes(
        &self,
        guild_id: u64,
        name: &str,
        description: Option<&str>,
        tags: &[String],
        mime_type: &str,
        bytes: &[u8],
        reason: Option<&str>,
    ) -> Result<Sticker, MicupError> {
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        let data_uri = format!("data:{mime_type};base64,{b64}");
        self.create_guild_sticker(guild_id, name, description, tags, &data_uri, reason)
            .await
    }

    /// Sunucu çıkartmasını günceller (`PATCH /guilds/{id}/stickers/{sticker_id}`).
    pub async fn edit_guild_sticker(
        &self,
        guild_id: u64,
        sticker_id: u64,
        name: Option<&str>,
        description: Option<&str>,
        tags: Option<&[String]>,
        reason: Option<&str>,
    ) -> Result<Sticker, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            name: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            description: Option<&'a str>,
            #[serde(skip_serializing_if = "Option::is_none")]
            tags: Option<&'a [String]>,
        }
        self.request_json_with_reason(
            reqwest::Method::PATCH,
            &format!("/guilds/{guild_id}/stickers/{sticker_id}"),
            Some(&Payload {
                name,
                description,
                tags,
            }),
            reason,
        )
        .await
    }

    /// Sunucu çıkartmasını siler (`DELETE /guilds/{id}/stickers/{sticker_id}`).
    pub async fn delete_guild_sticker(
        &self,
        guild_id: u64,
        sticker_id: u64,
        reason: Option<&str>,
    ) -> Result<(), MicupError> {
        self.delete_with_reason(&format!("/guilds/{guild_id}/stickers/{sticker_id}"), reason)
            .await
    }

    // =========================================================================
    // Üyeler ve Moderasyon (Members & Moderation)
    // =========================================================================

    /// Sunucu üyesini çeker (`GET /guilds/{id}/members/{user_id}`).
    pub async fn get_member(&self, guild_id: u64, user_id: u64) -> Result<Member, MicupError> {
        self.get(&format!("/guilds/{guild_id}/members/{user_id}"))
            .await
    }

    /// Sunucu üyelerini sayfalı olarak listeler (`GET /guilds/{id}/members`).
    pub async fn get_guild_members(
        &self,
        guild_id: u64,
        limit: Option<u64>,
        after: Option<u64>,
    ) -> Result<Vec<Member>, MicupError> {
        let lim = limit.unwrap_or(100).clamp(1, 1000);
        let path = match after {
            Some(after_id) => format!("/guilds/{guild_id}/members?limit={lim}&after={after_id}"),
            None => format!("/guilds/{guild_id}/members?limit={lim}"),
        };
        self.get(&path).await
    }

    /// Sunucu üyesini günceller (takma ad, roller, ses susturma/taşıma, zaman aşımı) (`PATCH /guilds/{id}/members/{user_id}`).
    pub async fn edit_member(
        &self,
        guild_id: u64,
        user_id: u64,
        patch: &Value,
        reason: Option<&str>,
    ) -> Result<Member, MicupError> {
        self.request_json_with_reason(
            reqwest::Method::PATCH,
            &format!("/guilds/{guild_id}/members/{user_id}"),
            Some(patch),
            reason,
        )
        .await
    }

    /// Botun kendi sunucu üye bilgilerini günceller (`PATCH /guilds/{id}/members/@me`).
    pub async fn edit_current_member(
        &self,
        guild_id: u64,
        patch: &Value,
    ) -> Result<Member, MicupError> {
        self.patch(&format!("/guilds/{guild_id}/members/@me"), patch)
            .await
    }

    /// Gelişmiş seçeneklerle üye yasaklar (`PUT /guilds/{id}/bans/{user_id}`).
    pub async fn ban_with_options(
        &self,
        guild_id: u64,
        user_id: u64,
        delete_message_seconds: Option<u64>,
        ban_duration_seconds: Option<u64>,
        reason: Option<&str>,
    ) -> Result<(), MicupError> {
        #[derive(Serialize)]
        struct BanPayload<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            delete_message_seconds: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            ban_duration_seconds: Option<u64>,
            #[serde(skip_serializing_if = "Option::is_none")]
            reason: Option<&'a str>,
        }
        self.request_empty_with_reason(
            reqwest::Method::PUT,
            &format!("/guilds/{guild_id}/bans/{user_id}"),
            Some(&BanPayload {
                delete_message_seconds,
                ban_duration_seconds,
                reason,
            }),
            reason,
        )
        .await
    }

    /// Tekil yasaklama bilgisini getirir (`GET /guilds/{id}/bans/{user_id}`).
    pub async fn get_ban(&self, guild_id: u64, user_id: u64) -> Result<Ban, MicupError> {
        self.get(&format!("/guilds/{guild_id}/bans/{user_id}"))
            .await
    }

    /// Sunucu üyelerini ada göre arar (`GET /guilds/{id}/members/search`).
    ///
    /// Micup'ta botlar sunucu başına saniyede 1 arama yapabilir.
    pub async fn search_guild_members(
        &self,
        guild_id: u64,
        query: &str,
        limit: Option<u64>,
    ) -> Result<Vec<Member>, MicupError> {
        let lim = limit.unwrap_or(20).min(100);
        let encoded = url_encode(query);
        self.get(&format!(
            "/guilds/{guild_id}/members/search?query={encoded}&limit={lim}"
        ))
        .await
    }

    /// Sunucudan üye atar (Kick: `DELETE /guilds/{id}/members/{user_id}`).
    pub async fn kick(
        &self,
        guild_id: u64,
        user_id: u64,
        reason: Option<&str>,
    ) -> Result<(), MicupError> {
        let path = format!("/guilds/{guild_id}/members/{user_id}");
        self.delete_with_reason(&path, reason).await
    }

    /// Sunucudan üyeyi yasaklar (Ban: `PUT /guilds/{id}/bans/{user_id}`).
    pub async fn ban(
        &self,
        guild_id: u64,
        user_id: u64,
        reason: Option<&str>,
    ) -> Result<(), MicupError> {
        #[derive(Serialize)]
        struct BanPayload<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            reason: Option<&'a str>,
        }
        self.put(
            &format!("/guilds/{guild_id}/bans/{user_id}"),
            &BanPayload { reason },
        )
        .await
    }

    /// Kullanıcının yasağını kaldırır (Unban: `DELETE /guilds/{id}/bans/{user_id}`).
    pub async fn unban(&self, guild_id: u64, user_id: u64) -> Result<(), MicupError> {
        self.delete(&format!("/guilds/{guild_id}/bans/{user_id}"))
            .await
    }

    /// Kullanıcıya zaman aşımı / susturma uygular (Timeout: `PATCH /guilds/{id}/members/{user_id}`).
    pub async fn set_timeout(
        &self,
        guild_id: u64,
        user_id: u64,
        until_iso8601: Option<&str>,
    ) -> Result<Member, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            communication_disabled_until: Option<&'a str>,
        }
        self.patch(
            &format!("/guilds/{guild_id}/members/{user_id}"),
            &Payload {
                communication_disabled_until: until_iso8601,
            },
        )
        .await
    }

    /// Üyeye rol verir (`PUT /guilds/{id}/members/{user_id}/roles/{role_id}`).
    pub async fn add_role(
        &self,
        guild_id: u64,
        user_id: u64,
        role_id: u64,
    ) -> Result<(), MicupError> {
        self.put_empty(&format!(
            "/guilds/{guild_id}/members/{user_id}/roles/{role_id}"
        ))
        .await
    }

    /// Üyeden rol alır (`DELETE /guilds/{id}/members/{user_id}/roles/{role_id}`).
    pub async fn remove_role(
        &self,
        guild_id: u64,
        user_id: u64,
        role_id: u64,
    ) -> Result<(), MicupError> {
        self.delete(&format!(
            "/guilds/{guild_id}/members/{user_id}/roles/{role_id}"
        ))
        .await
    }

    // =========================================================================
    // Mesajlar (Messages)
    // =========================================================================

    /// Bir kanala metin, Embed ve Buton/Menü bileşenleriyle mesaj gönderir.
    pub async fn send_message(
        &self,
        channel_id: u64,
        content: Option<&str>,
        embeds: Vec<Embed>,
        components: Vec<Component>,
    ) -> Result<Message, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            content: Option<&'a str>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            embeds: Vec<Embed>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            components: Vec<Component>,
        }
        let p = Payload {
            content,
            embeds,
            components,
        };
        self.post(&format!("/channels/{channel_id}/messages"), &p)
            .await
    }

    /// Dosya ekleriyle birlikte mesaj gönderir (`multipart/form-data`).
    pub async fn send_message_with_files(
        &self,
        channel_id: u64,
        content: Option<&str>,
        embeds: Vec<Embed>,
        components: Vec<Component>,
        files: Vec<(&str, Vec<u8>)>,
    ) -> Result<Message, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            content: Option<&'a str>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            embeds: Vec<Embed>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            components: Vec<Component>,
        }

        let p = Payload {
            content,
            embeds,
            components,
        };
        let payload_json = serde_json::to_string(&p)?;

        let build_form = || {
            let mut form = reqwest::multipart::Form::new();
            form = form.text("payload_json", payload_json.clone());
            for (i, (filename, bytes)) in files.iter().enumerate() {
                let part =
                    reqwest::multipart::Part::bytes(bytes.clone()).file_name(filename.to_string());
                form = form.part(format!("files[{i}]"), part);
            }
            form
        };

        let url = format!("{}/channels/{channel_id}/messages", self.base_url);
        let resp = self
            .execute_with_retry(|| self.http.post(&url).multipart(build_form()))
            .await?;
        Self::handle_response(resp).await
    }

    /// Mesaj detayını çeker (`GET /channels/{id}/messages/{message_id}`).
    pub async fn get_message(
        &self,
        channel_id: u64,
        message_id: u64,
    ) -> Result<Message, MicupError> {
        self.get(&format!("/channels/{channel_id}/messages/{message_id}"))
            .await
    }

    /// Kanaldaki son mesajları listeler (`GET /channels/{id}/messages?limit={limit}`).
    pub async fn get_channel_messages(
        &self,
        channel_id: u64,
        limit: Option<u64>,
    ) -> Result<Vec<Message>, MicupError> {
        let lim = limit.unwrap_or(50).min(100);
        self.get(&format!("/channels/{channel_id}/messages?limit={lim}"))
            .await
    }

    /// Mesajı düzenler (`PATCH /channels/{id}/messages/{message_id}`).
    pub async fn edit_message(
        &self,
        channel_id: u64,
        message_id: u64,
        content: Option<&str>,
        embeds: Vec<Embed>,
        components: Vec<Component>,
    ) -> Result<Message, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            content: Option<&'a str>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            embeds: Vec<Embed>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            components: Vec<Component>,
        }
        let p = Payload {
            content,
            embeds,
            components,
        };
        self.patch(&format!("/channels/{channel_id}/messages/{message_id}"), &p)
            .await
    }

    /// Ham JSON yükü ile mesajı düzenler (`components: []` / `embeds: []` temizleme destekli) (`PATCH /channels/{id}/messages/{message_id}`).
    pub async fn edit_message_payload(
        &self,
        channel_id: u64,
        message_id: u64,
        payload: &Value,
    ) -> Result<Message, MicupError> {
        self.patch(&format!("/channels/{channel_id}/messages/{message_id}"), payload)
            .await
    }

    /// Mesaj siler (`DELETE /channels/{id}/messages/{message_id}`).
    pub async fn delete_message(&self, channel_id: u64, message_id: u64) -> Result<(), MicupError> {
        self.delete(&format!("/channels/{channel_id}/messages/{message_id}"))
            .await
    }

    /// Toplu mesaj siler (Bulk delete: `POST /channels/{id}/messages/bulk-delete`).
    pub async fn bulk_delete_messages(
        &self,
        channel_id: u64,
        message_ids: &[u64],
    ) -> Result<(), MicupError> {
        self.bulk_delete_messages_with_reason(channel_id, message_ids, None)
            .await
    }

    /// Neden belirterek toplu mesaj siler (`POST /channels/{id}/messages/bulk-delete`).
    pub async fn bulk_delete_messages_with_reason(
        &self,
        channel_id: u64,
        message_ids: &[u64],
        reason: Option<&str>,
    ) -> Result<(), MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            message_ids: &'a [Id],
        }
        let ids: Vec<Id> = message_ids.iter().map(|id| Id(*id)).collect();
        self.request_empty_with_reason(
            reqwest::Method::POST,
            &format!("/channels/{channel_id}/messages/bulk-delete"),
            Some(&Payload { message_ids: &ids }),
            reason,
        )
        .await
    }

    /// Bir kanalda botun yazıyor olduğunu tetikler (`POST /channels/{id}/typing`).
    pub async fn trigger_typing(&self, channel_id: u64) -> Result<(), MicupError> {
        self.post_empty(&format!("/channels/{channel_id}/typing"))
            .await
    }

    // =========================================================================
    // Webhook İşlemleri
    // =========================================================================

    /// Webhook üzerinden mesaj gönderir (`POST /webhooks/{id}/{token}`).
    pub async fn execute_webhook(
        &self,
        webhook_id: u64,
        webhook_token: &str,
        content: Option<&str>,
        embeds: Vec<Embed>,
        components: Vec<Component>,
        wait: bool,
    ) -> Result<Option<Message>, MicupError> {
        #[derive(Serialize)]
        struct Payload<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            content: Option<&'a str>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            embeds: Vec<Embed>,
            #[serde(skip_serializing_if = "Vec::is_empty")]
            components: Vec<Component>,
        }
        let p = Payload {
            content,
            embeds,
            components,
        };
        let wait_param = if wait { "?wait=true" } else { "" };
        let url = format!("/webhooks/{webhook_id}/{webhook_token}{wait_param}");
        if wait {
            let msg: Message = self.post(&url, &p).await?;
            Ok(Some(msg))
        } else {
            self.request_empty_with_reason(reqwest::Method::POST, &url, Some(&p), None)
                .await?;
            Ok(None)
        }
    }

    /// Belirtilen kanaldaki webhook'ları çeker (`GET /channels/{id}/webhooks`).
    pub async fn get_channel_webhooks(&self, channel_id: u64) -> Result<Vec<Webhook>, MicupError> {
        self.get(&format!("/channels/{channel_id}/webhooks")).await
    }

    /// Yeni bir webhook oluşturur (`POST /channels/{id}/webhooks`).
    pub async fn create_webhook(
        &self,
        channel_id: u64,
        name: &str,
        avatar: Option<&str>,
    ) -> Result<Webhook, MicupError> {
        #[derive(Serialize)]
        struct CreateWebhookPayload<'a> {
            name: &'a str,
            #[serde(skip_serializing_if = "Option::is_none")]
            avatar: Option<&'a str>,
        }
        self.post(
            &format!("/channels/{channel_id}/webhooks"),
            &CreateWebhookPayload { name, avatar },
        )
        .await
    }

    /// Bir webhook'u siler (`DELETE /webhooks/{id}`).
    pub async fn delete_webhook(&self, webhook_id: u64) -> Result<(), MicupError> {
        self.delete(&format!("/webhooks/{webhook_id}")).await
    }

    // =========================================================================
    // Tepkiler (Reactions)
    // =========================================================================

    /// Mesaja tepki ekler (`PUT /channels/{id}/messages/{message_id}/reactions/{emoji}/@me`).
    pub async fn create_reaction(
        &self,
        channel_id: u64,
        message_id: u64,
        emoji: &str,
    ) -> Result<(), MicupError> {
        let enc = url_encode(emoji);
        self.put_empty(&format!(
            "/channels/{channel_id}/messages/{message_id}/reactions/{enc}/@me"
        ))
        .await
    }

    /// Mesaja tepki ekler (`PUT /channels/{id}/messages/{message_id}/reactions/{emoji}/@me`).
    pub async fn add_reaction(
        &self,
        channel_id: u64,
        message_id: u64,
        emoji: &str,
    ) -> Result<(), MicupError> {
        self.create_reaction(channel_id, message_id, emoji).await
    }

    /// Kendi tepkisini siler (`DELETE /channels/{id}/messages/{message_id}/reactions/{emoji}/@me`).
    pub async fn delete_own_reaction(
        &self,
        channel_id: u64,
        message_id: u64,
        emoji: &str,
    ) -> Result<(), MicupError> {
        let enc = url_encode(emoji);
        self.delete(&format!(
            "/channels/{channel_id}/messages/{message_id}/reactions/{enc}/@me"
        ))
        .await
    }

    /// Kendi tepkisini siler (`DELETE /channels/{id}/messages/{message_id}/reactions/{emoji}/@me`).
    pub async fn remove_reaction(
        &self,
        channel_id: u64,
        message_id: u64,
        emoji: &str,
    ) -> Result<(), MicupError> {
        self.delete_own_reaction(channel_id, message_id, emoji)
            .await
    }

    /// Bir kullanıcının tepkisini siler (`DELETE /channels/{id}/messages/{message_id}/reactions/{emoji}/{user_id}`).
    pub async fn delete_user_reaction(
        &self,
        channel_id: u64,
        message_id: u64,
        emoji: &str,
        user_id: u64,
    ) -> Result<(), MicupError> {
        let enc = url_encode(emoji);
        self.delete(&format!(
            "/channels/{channel_id}/messages/{message_id}/reactions/{enc}/{user_id}"
        ))
        .await
    }

    /// Bir kullanıcının tepkisini siler (`DELETE /channels/{id}/messages/{message_id}/reactions/{emoji}/{user_id}`).
    pub async fn remove_user_reaction(
        &self,
        channel_id: u64,
        message_id: u64,
        emoji: &str,
        user_id: u64,
    ) -> Result<(), MicupError> {
        self.delete_user_reaction(channel_id, message_id, emoji, user_id)
            .await
    }

    /// Bir tepkiyi veren kullanıcıları listeler (`GET /channels/{id}/messages/{message_id}/reactions/{emoji}`).
    pub async fn get_reactions(
        &self,
        channel_id: u64,
        message_id: u64,
        emoji: &str,
        limit: Option<u64>,
    ) -> Result<Vec<User>, MicupError> {
        let enc = url_encode(emoji);
        let lim = limit.unwrap_or(25).min(100);
        self.get(&format!(
            "/channels/{channel_id}/messages/{message_id}/reactions/{enc}?limit={lim}"
        ))
        .await
    }

    // =========================================================================
    // Sabitleme (Pins)
    // =========================================================================

    /// Mesajı kanalda sabitler (`PUT /channels/{id}/pins/{message_id}`).
    pub async fn pin_message(&self, channel_id: u64, message_id: u64) -> Result<(), MicupError> {
        self.put_empty(&format!("/channels/{channel_id}/pins/{message_id}"))
            .await
    }

    /// Sabitlenmiş mesajı kaldırır (`DELETE /channels/{id}/pins/{message_id}`).
    pub async fn unpin_message(&self, channel_id: u64, message_id: u64) -> Result<(), MicupError> {
        self.delete(&format!("/channels/{channel_id}/pins/{message_id}"))
            .await
    }

    /// Sabitlenmiş mesajları listeler (`GET /channels/{id}/pins`).
    pub async fn get_pinned_messages(&self, channel_id: u64) -> Result<Vec<Message>, MicupError> {
        self.get(&format!("/channels/{channel_id}/pins")).await
    }

    // =========================================================================
    // 3B Oda Sahnesi (3D Voice Room Stage)
    // =========================================================================

    /// Bir sesli kanalın 3B oda sahnesini getirir (`GET /channels/{id}/voice-room/stage`).
    ///
    /// Kanalda kimse yoksa veya sahne kurulmamışsa `Ok(None)` döner.
    pub async fn get_voice_room_stage(
        &self,
        channel_id: u64,
    ) -> Result<Option<VoiceRoomStage>, MicupError> {
        let resp: VoiceRoomStageResponse = self
            .get(&format!("/channels/{channel_id}/voice-room/stage"))
            .await?;
        Ok(resp.stage)
    }

    /// Bir sesli kanalın 3B oda sahnesini kurar veya günceller (`PUT /channels/{id}/voice-room/stage`).
    ///
    /// Bot odada NPC karakteri olarak görünür, TV panosu veya YouTube videosu gösterir.
    pub async fn set_voice_room_stage(
        &self,
        channel_id: u64,
        stage: &SetVoiceRoomStage,
    ) -> Result<VoiceRoomStage, MicupError> {
        self.put(&format!("/channels/{channel_id}/voice-room/stage"), stage)
            .await
    }

    /// 3B oda sahnesini temizler / kaldırır (`DELETE /channels/{id}/voice-room/stage`).
    pub async fn clear_voice_room_stage(&self, channel_id: u64) -> Result<(), MicupError> {
        self.delete(&format!("/channels/{channel_id}/voice-room/stage"))
            .await
    }

    /// 3B ses odasındaki koltuk doluluk durumunu getirir (`GET /channels/{id}/voice-room/seats`).
    pub async fn get_voice_room_seats(
        &self,
        channel_id: u64,
    ) -> Result<VoiceRoomSeatsResponse, MicupError> {
        self.get(&format!("/channels/{channel_id}/voice-room/seats"))
            .await
    }

    /// 3B odadaki herkese tek seferlik efekt / an gönderir (`POST /channels/{id}/voice-room/stage/effects`).
    ///
    /// Konfeti, spot ışığı (`Spotlight`) veya sunucu karakter hareketi (`Wave`, `Dance`, `Jump`, `Emoji`).
    pub async fn send_voice_room_effect(
        &self,
        channel_id: u64,
        effect: &VoiceRoomEffect,
    ) -> Result<(), MicupError> {
        self.request_empty_with_reason(
            reqwest::Method::POST,
            &format!("/channels/{channel_id}/voice-room/stage/effects"),
            Some(effect),
            None,
        )
        .await
    }

    // =========================================================================
    // Slash Komutları (Application Commands)
    // =========================================================================

    /// Global slash komutlarını listeler (`GET /applications/{app_id}/commands`).
    pub async fn get_global_commands(
        &self,
        application_id: u64,
    ) -> Result<Vec<crate::commands::Command>, MicupError> {
        self.get(&format!("/applications/{application_id}/commands"))
            .await
    }

    /// Global slash komutlarını toplu olarak günceller / kaydeder (`PUT /applications/{app_id}/commands`).
    pub async fn set_global_commands(
        &self,
        application_id: u64,
        commands: &[crate::commands::CreateCommand],
    ) -> Result<Vec<crate::commands::Command>, MicupError> {
        self.put(
            &format!("/applications/{application_id}/commands"),
            &commands,
        )
        .await
    }

    /// Sunucuya özel slash komutlarını listeler (`GET /applications/{app_id}/guilds/{guild_id}/commands`).
    pub async fn get_guild_commands(
        &self,
        application_id: u64,
        guild_id: u64,
    ) -> Result<Vec<crate::commands::Command>, MicupError> {
        self.get(&format!(
            "/applications/{application_id}/guilds/{guild_id}/commands"
        ))
        .await
    }

    /// Sunucuya özel slash komutlarını toplu günceller (`PUT /applications/{app_id}/guilds/{guild_id}/commands`).
    pub async fn set_guild_commands(
        &self,
        application_id: u64,
        guild_id: u64,
        commands: &[CreateCommand],
    ) -> Result<Vec<Command>, MicupError> {
        self.put(
            &format!("/applications/{application_id}/guilds/{guild_id}/commands"),
            &commands,
        )
        .await
    }

    /// Tekil global komut oluşturur veya günceller (`POST /applications/{app_id}/commands`).
    pub async fn create_global_command(
        &self,
        application_id: u64,
        command: &CreateCommand,
    ) -> Result<Command, MicupError> {
        self.post(&format!("/applications/{application_id}/commands"), command)
            .await
    }

    /// Tekil global komutu düzenler (`PATCH /applications/{app_id}/commands/{cmd_id}`).
    pub async fn edit_global_command(
        &self,
        application_id: u64,
        command_id: u64,
        patch: &Value,
    ) -> Result<Command, MicupError> {
        self.patch(
            &format!("/applications/{application_id}/commands/{command_id}"),
            patch,
        )
        .await
    }

    /// Tekil global komutu siler (`DELETE /applications/{app_id}/commands/{cmd_id}`).
    pub async fn delete_global_command(
        &self,
        application_id: u64,
        command_id: u64,
    ) -> Result<(), MicupError> {
        self.delete(&format!(
            "/applications/{application_id}/commands/{command_id}"
        ))
        .await
    }

    /// Tekil sunucu komutu oluşturur veya günceller (`POST /applications/{app_id}/guilds/{guild_id}/commands`).
    pub async fn create_guild_command(
        &self,
        application_id: u64,
        guild_id: u64,
        command: &CreateCommand,
    ) -> Result<Command, MicupError> {
        self.post(
            &format!("/applications/{application_id}/guilds/{guild_id}/commands"),
            command,
        )
        .await
    }

    /// Tekil sunucu komutunu düzenler (`PATCH /applications/{app_id}/guilds/{guild_id}/commands/{cmd_id}`).
    pub async fn edit_guild_command(
        &self,
        application_id: u64,
        guild_id: u64,
        command_id: u64,
        patch: &Value,
    ) -> Result<Command, MicupError> {
        self.patch(
            &format!("/applications/{application_id}/guilds/{guild_id}/commands/{command_id}"),
            patch,
        )
        .await
    }

    /// Tekil sunucu komutunu siler (`DELETE /applications/{app_id}/guilds/{guild_id}/commands/{cmd_id}`).
    pub async fn delete_guild_command(
        &self,
        application_id: u64,
        guild_id: u64,
        command_id: u64,
    ) -> Result<(), MicupError> {
        self.delete(&format!(
            "/applications/{application_id}/guilds/{guild_id}/commands/{command_id}"
        ))
        .await
    }

    // =========================================================================
    // Etkileşim Yanıtları (Interaction Responses)
    // =========================================================================

    /// Gelen etkileşime (Slash komut veya buton) ilk yanıtı verir (`POST /interactions/{id}/{token}/callback`).
    pub async fn create_interaction_response(
        &self,
        interaction_id: u64,
        interaction_token: &str,
        response: &crate::interaction::InteractionResponse,
    ) -> Result<(), MicupError> {
        self.request_empty_with_reason(
            reqwest::Method::POST,
            &format!("/interactions/{interaction_id}/{interaction_token}/callback"),
            Some(response),
            None,
        )
        .await
    }

    /// Defer edilmiş etkileşime sonradan takip yanıtı (followup) gönderir.
    pub async fn create_followup_message(
        &self,
        application_id: u64,
        interaction_token: &str,
        message: &crate::interaction::InteractionResponseMessage,
    ) -> Result<Value, MicupError> {
        self.post(
            &format!("/webhooks/{application_id}/{interaction_token}"),
            message,
        )
        .await
    }

    /// Micup'a özgü idempotent etkileşim takip mesajı uç noktası (`POST /interactions/{interaction_id}/followups`).
    pub async fn create_interaction_followup_idempotent(
        &self,
        interaction_id: u64,
        idempotency_key: &str,
        message: &crate::interaction::InteractionResponseMessage,
    ) -> Result<Message, MicupError> {
        let url = format!("{}/interactions/{interaction_id}/followups", self.base_url);
        let resp = self
            .execute_with_retry(|| {
                self.http
                    .post(&url)
                    .header("Idempotency-Key", idempotency_key)
                    .json(message)
            })
            .await?;
        Self::handle_response(resp).await
    }

    /// Etkileşimin orijinal yanıt mesajını getirir (`GET /webhooks/{app_id}/{token}/messages/@original`).
    pub async fn get_original_interaction_response(
        &self,
        application_id: u64,
        interaction_token: &str,
    ) -> Result<Message, MicupError> {
        self.get(&format!(
            "/webhooks/{application_id}/{interaction_token}/messages/@original"
        ))
        .await
    }

    /// Etkileşimin orijinal yanıt mesajını günceller (`PATCH /webhooks/{app_id}/{token}/messages/@original`).
    pub async fn edit_original_interaction_response(
        &self,
        application_id: u64,
        interaction_token: &str,
        message: &crate::interaction::InteractionResponseMessage,
    ) -> Result<Message, MicupError> {
        self.patch(
            &format!("/webhooks/{application_id}/{interaction_token}/messages/@original"),
            message,
        )
        .await
    }

    /// Etkileşimin orijinal yanıt mesajını siler (`DELETE /webhooks/{app_id}/{token}/messages/@original`).
    pub async fn delete_original_interaction_response(
        &self,
        application_id: u64,
        interaction_token: &str,
    ) -> Result<(), MicupError> {
        self.delete(&format!(
            "/webhooks/{application_id}/{interaction_token}/messages/@original"
        ))
        .await
    }

    /// Etkileşim takip mesajını (followup) düzenler (`PATCH /webhooks/{app_id}/{token}/messages/{msg_id}`).
    pub async fn edit_followup_message(
        &self,
        application_id: u64,
        interaction_token: &str,
        message_id: u64,
        message: &crate::interaction::InteractionResponseMessage,
    ) -> Result<Message, MicupError> {
        self.patch(
            &format!("/webhooks/{application_id}/{interaction_token}/messages/{message_id}"),
            message,
        )
        .await
    }

    /// Etkileşim takip mesajını (followup) siler (`DELETE /webhooks/{app_id}/{token}/messages/{msg_id}`).
    pub async fn delete_followup_message(
        &self,
        application_id: u64,
        interaction_token: &str,
        message_id: u64,
    ) -> Result<(), MicupError> {
        self.delete(&format!(
            "/webhooks/{application_id}/{interaction_token}/messages/{message_id}"
        ))
        .await
    }

    // =========================================================================
    // Denetim Kaydı, Yasaklar ve Davetler (Audit Logs, Bans, Invites)
    // =========================================================================

    /// Sunucu denetim kaydını çeker (`GET /guilds/{id}/audit-logs`).
    pub async fn get_audit_logs(
        &self,
        guild_id: u64,
        limit: Option<u64>,
    ) -> Result<AuditLog, MicupError> {
        self.get_audit_logs_filtered(guild_id, None, None, None, None, limit)
            .await
    }

    /// Sunucu denetim kaydını filtrelerle çeker (`GET /guilds/{id}/audit-logs`).
    pub async fn get_audit_logs_filtered(
        &self,
        guild_id: u64,
        user_id: Option<u64>,
        action_type: Option<u64>,
        before: Option<u64>,
        after: Option<u64>,
        limit: Option<u64>,
    ) -> Result<AuditLog, MicupError> {
        let mut params = vec![format!("limit={}", limit.unwrap_or(50).clamp(1, 100))];
        if let Some(uid) = user_id {
            params.push(format!("user_id={uid}"));
        }
        if let Some(at) = action_type {
            params.push(format!("action_type={at}"));
        }
        if let Some(b) = before {
            params.push(format!("before={b}"));
        }
        if let Some(a) = after {
            params.push(format!("after={a}"));
        }
        self.get(&format!("/guilds/{guild_id}/audit-logs?{}", params.join("&")))
            .await
    }

    /// Sunucudaki yasaklı kullanıcıları listeler (`GET /guilds/{id}/bans`).
    pub async fn get_bans(&self, guild_id: u64) -> Result<Vec<Ban>, MicupError> {
        self.get(&format!("/guilds/{guild_id}/bans")).await
    }

    /// Sunucudaki davetleri listeler (`GET /guilds/{id}/invites`).
    pub async fn get_guild_invites(&self, guild_id: u64) -> Result<Vec<Invite>, MicupError> {
        self.get(&format!("/guilds/{guild_id}/invites")).await
    }

    /// Belirli bir davetin bilgisini getirir (`GET /invites/{code}`).
    pub async fn get_invite(&self, code: &str, with_counts: bool) -> Result<Invite, MicupError> {
        let enc = url_encode(code);
        let q = if with_counts {
            "?with_counts=true"
        } else {
            ""
        };
        self.get(&format!("/invites/{enc}{q}")).await
    }

    /// Bir daveti iptal eder / siler (`DELETE /invites/{code}`).
    pub async fn delete_invite(&self, code: &str, reason: Option<&str>) -> Result<(), MicupError> {
        let enc = url_encode(code);
        self.delete_with_reason(&format!("/invites/{enc}"), reason)
            .await
    }

    // =========================================================================
    // Dahili HTTP yardımcıları (429 Hız Sınırı Korumalı)
    // =========================================================================

    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, MicupError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self.execute_with_retry(|| self.http.get(&url)).await?;
        Self::handle_response(resp).await
    }

    async fn post<P: Serialize, T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        payload: &P,
    ) -> Result<T, MicupError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .execute_with_retry(|| self.http.post(&url).json(payload))
            .await?;
        Self::handle_response(resp).await
    }

    async fn patch<P: Serialize, T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        payload: &P,
    ) -> Result<T, MicupError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .execute_with_retry(|| self.http.patch(&url).json(payload))
            .await?;
        Self::handle_response(resp).await
    }

    async fn put<P: Serialize, T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        payload: &P,
    ) -> Result<T, MicupError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .execute_with_retry(|| self.http.put(&url).json(payload))
            .await?;
        Self::handle_response(resp).await
    }

    async fn put_empty(&self, path: &str) -> Result<(), MicupError> {
        self.request_empty_with_reason::<Value>(reqwest::Method::PUT, path, None, None)
            .await
    }

    async fn post_empty(&self, path: &str) -> Result<(), MicupError> {
        self.request_empty_with_reason::<Value>(reqwest::Method::POST, path, None, None)
            .await
    }

    async fn delete(&self, path: &str) -> Result<(), MicupError> {
        self.request_empty_with_reason::<Value>(reqwest::Method::DELETE, path, None, None)
            .await
    }

    async fn delete_json<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
    ) -> Result<T, MicupError> {
        self.request_json_with_reason::<Value, T>(reqwest::Method::DELETE, path, None, None)
            .await
    }

    async fn delete_with_reason(&self, path: &str, reason: Option<&str>) -> Result<(), MicupError> {
        self.request_empty_with_reason::<Value>(reqwest::Method::DELETE, path, None, reason)
            .await
    }

    fn build_request<P: Serialize + ?Sized>(
        &self,
        method: &reqwest::Method,
        url: &str,
        payload: Option<&P>,
        reason: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let mut req = self.http.request(method.clone(), url);
        if let Some(r) = reason {
            req = req.header("X-Audit-Log-Reason", url_encode(r));
        }
        if let Some(body) = payload {
            req = req.json(body);
        } else if matches!(
            *method,
            reqwest::Method::POST | reqwest::Method::PUT | reqwest::Method::PATCH
        ) {
            req = req.header("Content-Length", 0);
        }
        req
    }

    async fn request_json_with_reason<P: Serialize + ?Sized, T: serde::de::DeserializeOwned>(
        &self,
        method: reqwest::Method,
        path: &str,
        payload: Option<&P>,
        reason: Option<&str>,
    ) -> Result<T, MicupError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .execute_with_retry(|| self.build_request(&method, &url, payload, reason))
            .await?;
        Self::handle_response(resp).await
    }

    async fn request_empty_with_reason<P: Serialize + ?Sized>(
        &self,
        method: reqwest::Method,
        path: &str,
        payload: Option<&P>,
        reason: Option<&str>,
    ) -> Result<(), MicupError> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .execute_with_retry(|| self.build_request(&method, &url, payload, reason))
            .await?;
        Self::handle_empty_response(resp).await
    }

    async fn handle_empty_response(resp: reqwest::Response) -> Result<(), MicupError> {
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            if status == 429 {
                return Err(MicupError::RateLimited(format!(
                    "429 Too Many Requests: {body}"
                )));
            }
            return Err(MicupError::Api {
                status,
                message: body,
            });
        }
        Ok(())
    }

    /// 429 yanıtında `Retry-After` başlığını asenkron bekleme süresine dönüştürür.
    pub(crate) fn parse_retry_after(resp: &reqwest::Response) -> Duration {
        if let Some(header_val) = resp.headers().get(RETRY_AFTER) {
            if let Ok(s) = header_val.to_str() {
                if let Ok(secs) = s.trim().parse::<f64>() {
                    if secs > 0.0 && secs.is_finite() {
                        return Duration::from_millis((secs * 1000.0).ceil() as u64);
                    }
                }
            }
        }
        // Başlık bulunamazsa veya geçersizse varsayılan 1 saniye bekle
        Duration::from_secs(1)
    }

    /// İstek yöntemine ve URL yoluna göre proaktif hız sınırı (bucket) anahtarı üretir.
    /// Discord/Fluxer kuralına uygun olarak `channels/{id}`, `guilds/{id}`, `webhooks/{id}`
    /// ana kaynak kimliklerini korur, diğer sayısal segmentleri `:id` olarak gruplar.
    pub(crate) fn rate_limit_bucket(method: &str, url: &str) -> String {
        let path_part = url
            .split('?')
            .next()
            .unwrap_or(url)
            .split("://")
            .nth(1)
            .and_then(|s| s.find('/').map(|idx| &s[idx..]))
            .unwrap_or(url);
        let mut out = String::with_capacity(method.len() + path_part.len() + 2);
        out.push_str(method);
        out.push(':');
        let mut prev_seg = "";
        for seg in path_part.split('/').filter(|s| !s.is_empty()) {
            out.push('/');
            let is_numeric = !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit());
            let is_major_parent = matches!(prev_seg, "channels" | "guilds" | "webhooks");
            if is_numeric && !is_major_parent {
                out.push_str(":id");
            } else {
                out.push_str(seg);
            }
            prev_seg = seg;
        }
        out
    }

    fn record_rate_limit_headers(&self, bucket: Option<&str>, resp: &reqwest::Response) {
        let headers = resp.headers();
        let remaining = headers
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        if remaining != Some(0) {
            return;
        }
        let reset_after = headers
            .get("x-ratelimit-reset-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v > 0.0)
            .map(|secs| Duration::from_millis((secs.min(60.0) * 1000.0).ceil() as u64));
        let Some(wait) = reset_after else {
            return;
        };
        let is_global = headers
            .get("x-ratelimit-global")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|s| s.eq_ignore_ascii_case("true"));
        let key = if is_global {
            "__global__".to_string()
        } else if let Some(b) = bucket {
            b.to_string()
        } else {
            return;
        };
        if let Ok(mut map) = self.rate_limits.lock() {
            let now = Instant::now();
            if map.len() > 256 {
                map.retain(|_, until| *until > now);
            }
            map.insert(key, now + wait);
        }
    }

    async fn wait_for_proactive_rate_limit(&self, bucket: Option<&str>) {
        let wait = {
            let Ok(mut map) = self.rate_limits.lock() else {
                return;
            };
            let now = Instant::now();
            let mut max_until: Option<Instant> = None;
            for k in [Some("__global__"), bucket].into_iter().flatten() {
                if let Some(&until) = map.get(k) {
                    if until > now {
                        max_until = Some(match max_until {
                            Some(cur) if cur > until => cur,
                            _ => until,
                        });
                    } else {
                        map.remove(k);
                    }
                }
            }
            max_until.map(|u| u.saturating_duration_since(now).min(Duration::from_secs(30)))
        };
        if let Some(d) = wait {
            if !d.is_zero() {
                tracing::debug!(
                    bucket = ?bucket,
                    wait_ms = d.as_millis(),
                    "Proaktif hız sınırı beklemesi (X-RateLimit-Remaining: 0)"
                );
                tokio::time::sleep(d).await;
            }
        }
    }

    async fn execute_with_retry<F>(&self, make_req: F) -> Result<reqwest::Response, MicupError>
    where
        F: Fn() -> reqwest::RequestBuilder,
    {
        let bucket = make_req()
            .try_clone()
            .and_then(|b| b.build().ok())
            .map(|r| Self::rate_limit_bucket(r.method().as_str(), r.url().as_str()));

        let mut retries = 0;
        loop {
            self.wait_for_proactive_rate_limit(bucket.as_deref()).await;
            let resp = make_req().send().await?;
            self.record_rate_limit_headers(bucket.as_deref(), &resp);
            let status = resp.status();
            if status.as_u16() == 429 {
                if retries < self.max_retries {
                    let duration = Self::parse_retry_after(&resp);
                    let wait_secs = duration.as_secs_f64();
                    tracing::warn!(
                        retry_after_secs = wait_secs,
                        retries = retries + 1,
                        max_retries = self.max_retries,
                        "Micup API 429 Hız Sınırı: bekleniyor ve tekrar denenecek..."
                    );
                    tokio::time::sleep(duration).await;
                    retries += 1;
                    continue;
                } else {
                    let body = resp.text().await.unwrap_or_default();
                    let msg = if body.is_empty() {
                        "429 Too Many Requests (maksimum yeniden deneme sayısına ulaşıldı)"
                            .to_string()
                    } else {
                        format!("429 Too Many Requests: {body}")
                    };
                    return Err(MicupError::RateLimited(msg));
                }
            }
            return Ok(resp);
        }
    }

    async fn handle_response<T: serde::de::DeserializeOwned>(
        resp: reqwest::Response,
    ) -> Result<T, MicupError> {
        let status = resp.status();
        if status.as_u16() == 429 {
            let body = resp.text().await.unwrap_or_default();
            return Err(MicupError::RateLimited(format!(
                "429 Too Many Requests: {body}"
            )));
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(MicupError::Api {
                status: status.as_u16(),
                message: body,
            });
        }
        let parsed = resp.json::<T>().await?;
        Ok(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_client_builder_and_retries() {
        let client = Client::new("test_token").unwrap();
        assert_eq!(client.max_retries(), 3);
        let client = client.with_max_retries(5);
        assert_eq!(client.max_retries(), 5);
        assert_eq!(client.token(), "test_token");
    }

    #[tokio::test]
    async fn test_rate_limit_retry_success() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        tokio::spawn(async move {
            // İlk istek 429 döner
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let response = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0.02\r\nContent-Length: 12\r\n\r\nrate limited";
                let _ = socket.write_all(response.as_bytes()).await;
            }
            // İkinci istek 200 OK döner
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = socket.read(&mut buf).await;
                let body =
                    r#"{"id":"100","username":"retry_bot","discriminator":"0001","avatar":null}"#;
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
            }
        });

        let mut client = Client::new("test_token").unwrap();
        client.base_url = format!("http://127.0.0.1:{port}");
        let client = client.with_max_retries(2);

        let user: User = client
            .get("/users/@me")
            .await
            .expect("Yeniden deneme ile başarılı olmalı");
        assert_eq!(user.username, "retry_bot");
    }

    #[tokio::test]
    async fn test_rate_limit_retry_and_exceeded() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        tokio::spawn(async move {
            for _ in 0..3 {
                if let Ok((mut socket, _)) = listener.accept().await {
                    let mut buf = [0u8; 1024];
                    let _ = socket.read(&mut buf).await;
                    let response = "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 0.01\r\nContent-Length: 12\r\n\r\nrate limited";
                    let _ = socket.write_all(response.as_bytes()).await;
                }
            }
        });

        let mut client = Client::new("test_token").unwrap();
        client.base_url = format!("http://127.0.0.1:{port}");
        let client = client.with_max_retries(1);

        let res: Result<User, MicupError> = client.get("/users/@me").await;
        assert!(res.is_err());
        match res.unwrap_err() {
            MicupError::RateLimited(msg) => {
                assert!(msg.contains("429"));
            }
            other => panic!("Beklenen RateLimited hatası, alınan: {:?}", other),
        }
    }

    #[tokio::test]
    async fn test_bulk_delete_payload_204_and_encoded_audit_reason() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 4096];
            let n = socket.read(&mut buf).await.unwrap();
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let response = "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n";
            let _ = socket.write_all(response.as_bytes()).await;
            req
        });

        let mut client = Client::new("test_token").unwrap();
        client.base_url = format!("http://127.0.0.1:{port}");
        client
            .bulk_delete_messages_with_reason(10, &[101, 102], Some("Spam temizliği!"))
            .await
            .expect("204 No Content toplu silme başarılı olmalı");

        let captured_req = server.await.unwrap();
        assert!(captured_req.starts_with("POST /channels/10/messages/bulk-delete "));
        assert!(
            captured_req.contains("\"message_ids\":[\"101\",\"102\"]"),
            "Beklenen message_ids gövdesi gelmedi: {captured_req}"
        );
        let lower = captured_req.to_ascii_lowercase();
        assert!(
            lower.contains("x-audit-log-reason: spam%20temizli%c4%9fi%21"),
            "Yüzde kodlu X-Audit-Log-Reason bulunamadı: {captured_req}"
        );
    }

    #[tokio::test]
    async fn test_execute_webhook_no_wait_204_and_voice_room_seats() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        tokio::spawn(async move {
            // 1. execute_webhook(wait=false) -> 204 No Content
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let resp = "HTTP/1.1 204 No Content\r\nContent-Length: 0\r\n\r\n";
                let _ = socket.write_all(resp.as_bytes()).await;
            }
            // 2. get_voice_room_seats -> 200 JSON
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 2048];
                let _ = socket.read(&mut buf).await;
                let body = r#"{"seats":[{"seat":"podium_1","user_id":"777"}]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            }
            // 3. create_guild_sticker_bytes -> 201 JSON
            if let Ok((mut socket, _)) = listener.accept().await {
                let mut buf = vec![0u8; 4096];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                assert!(req.contains("data:image/png;base64,"));
                let body = r#"{"id":"888","name":"parti","description":"","tags":["fun"],"animated":false,"nsfw":false}"#;
                let resp = format!(
                    "HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });

        let mut client = Client::new("test_token").unwrap();
        client.base_url = format!("http://127.0.0.1:{port}");

        let msg_opt = client
            .execute_webhook(55, "tok", Some("selam"), vec![], vec![], false)
            .await
            .unwrap();
        assert!(msg_opt.is_none());

        let seats = client.get_voice_room_seats(99).await.unwrap();
        assert_eq!(seats.seats.len(), 1);
        assert_eq!(seats.seats[0].user_id.get(), 777);

        let sticker = client
            .create_guild_sticker_bytes(
                10,
                "parti",
                None,
                &["fun".to_string()],
                "image/png",
                b"pngdata",
                None,
            )
            .await
            .unwrap();
        assert_eq!(sticker.id.get(), 888);
        assert_eq!(sticker.name, "parti");
    }

    #[tokio::test]
    async fn test_proactive_rate_limit_bucket_and_wait() {
        assert_eq!(
            Client::rate_limit_bucket(
                "PATCH",
                "https://micup.gg/api/v10/channels/12345/messages/999888?foo=1"
            ),
            "PATCH:/api/v10/channels/12345/messages/:id"
        );
        assert_eq!(
            Client::rate_limit_bucket(
                "DELETE",
                "https://micup.gg/api/v10/guilds/777/members/555"
            ),
            "DELETE:/api/v10/guilds/777/members/:id"
        );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();

        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            for i in 0..2 {
                if let Ok((mut socket, _)) = listener.accept().await {
                    let mut buf = [0u8; 2048];
                    let _ = socket.read(&mut buf).await;
                    let body = r#"{"id":"1","username":"bot"}"#;
                    let extra = if i == 0 {
                        "X-RateLimit-Remaining: 0\r\nX-RateLimit-Reset-After: 0.08\r\n"
                    } else {
                        "X-RateLimit-Remaining: 4\r\n"
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                }
            }
        });

        let mut client = Client::new("test_token").unwrap();
        client.base_url = format!("http://127.0.0.1:{port}");

        let _ = client.current_user().await.unwrap();
        let t0 = Instant::now();
        let _ = client.current_user().await.unwrap();
        assert!(
            t0.elapsed() >= Duration::from_millis(65),
            "Proaktif rate-limit beklemesi tetiklenmedi: {:?}",
            t0.elapsed()
        );
    }
}
