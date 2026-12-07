use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::embed::Embed;
use crate::models::{deserialize_null_default, Channel, Guild, Id, Member, User};

/// Kanal mesajına eklenen veya referenced olarak gösterilen özet mesaj bilgisi.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct MessageReference {
    #[serde(default)]
    pub message_id: Option<Id>,
    #[serde(default)]
    pub channel_id: Option<Id>,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub fail_if_not_exists: Option<bool>,
}

/// Bir kanal mesajı. Micup'ın göndermediği alanlar varsayılan değerlere eşlenir.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Message {
    pub id: Id,
    #[serde(rename = "type", default, deserialize_with = "deserialize_null_default")]
    pub kind: u64,
    #[serde(default)]
    pub channel_id: Option<Id>,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub author: Option<User>,
    #[serde(default)]
    pub member: Option<Member>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub content: String,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub edited_timestamp: Option<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub tts: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub pinned: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub mention_everyone: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub mentions: Vec<User>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub mention_roles: Vec<Id>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub flags: u64,
    #[serde(default)]
    pub webhook_id: Option<Id>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub embeds: Vec<Embed>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub attachments: Vec<Attachment>,
    /// Bileşenler ham JSON olarak tutulur; gönderim için `Component` kullanın.
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub components: Vec<Value>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub reactions: Vec<Reaction>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub stickers: Vec<Sticker>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub sticker_items: Vec<StickerItem>,
    #[serde(default)]
    pub message_reference: Option<MessageReference>,
    #[serde(default)]
    pub referenced_message: Option<Box<Message>>,
    #[serde(default)]
    pub nonce: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reaction {
    pub count: u64,
    #[serde(default)]
    pub me: bool,
    pub emoji: Emoji,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Attachment {
    pub id: Id,
    pub filename: String,
    #[serde(default)]
    pub size: u64,
    pub url: String,
    #[serde(default)]
    pub proxy_url: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub height: Option<u64>,
    #[serde(default)]
    pub width: Option<u64>,
    #[serde(default)]
    pub ephemeral: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Emoji {
    #[serde(default)]
    pub id: Option<Id>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub animated: bool,
    #[serde(default)]
    pub nsfw: bool,
    #[serde(default)]
    pub user: Option<User>,
}

/// Mesaj içinde özet çıkartma bilgisi.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct StickerItem {
    #[serde(default)]
    pub id: Id,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub format_type: Option<u64>,
}

/// `tags` gibi alanları hem `["a", "b"]` dizisi, hem `"✨"` / `"a, b"` tek dizesi, hem de `null` olarak ayrıştırır.
fn deserialize_string_or_vec<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let val = Option::<Value>::deserialize(deserializer)?;
    Ok(match val {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::String(s)) => s
            .split(',')
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect(),
        Some(Value::Array(arr)) => arr
            .into_iter()
            .filter_map(|v| match v {
                Value::String(s) => {
                    let t = s.trim();
                    if t.is_empty() {
                        None
                    } else {
                        Some(t.to_string())
                    }
                }
                Value::Null => None,
                other => Some(other.to_string()),
            })
            .collect(),
        Some(other) => vec![other.to_string()],
    })
}

/// Micup sunucu çıkartması (Sticker).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Sticker {
    #[serde(default)]
    pub id: Id,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub description: String,
    #[serde(default, deserialize_with = "deserialize_string_or_vec")]
    pub tags: Vec<String>,
    #[serde(default)]
    pub animated: bool,
    #[serde(default)]
    pub nsfw: bool,
    #[serde(default)]
    pub format_type: Option<u64>,
    #[serde(rename = "type", default)]
    pub kind: Option<u64>,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub available: Option<bool>,
    #[serde(default)]
    pub user: Option<User>,
}

impl Sticker {
    pub fn url(&self) -> String {
        crate::cdn::sticker_url_with_options(self.id.get(), self.animated)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Invite {
    #[serde(default)]
    pub code: String,
    #[serde(rename = "type", default)]
    pub kind: Option<u64>,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub channel_id: Option<Id>,
    #[serde(default)]
    pub guild: Option<Guild>,
    #[serde(default)]
    pub channel: Option<Channel>,
    #[serde(default)]
    pub inviter: Option<User>,
    #[serde(default)]
    pub uses: Option<u64>,
    #[serde(default)]
    pub max_uses: Option<u64>,
    #[serde(default)]
    pub max_age: Option<u64>,
    #[serde(default)]
    pub temporary: Option<bool>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub member_count: Option<u64>,
    #[serde(default)]
    pub presence_count: Option<u64>,
    #[serde(default)]
    pub approximate_member_count: Option<u64>,
    #[serde(default)]
    pub approximate_presence_count: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Webhook {
    #[serde(default)]
    pub id: Id,
    #[serde(rename = "type", default)]
    pub kind: u64,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub channel_id: Option<Id>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, alias = "avatar_hash")]
    pub avatar: Option<String>,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AuditLogChange {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub old_value: Option<Value>,
    #[serde(default)]
    pub new_value: Option<Value>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AuditLogOptions {
    #[serde(default)]
    pub channel_id: Option<String>,
    #[serde(default)]
    pub count: Option<u64>,
    #[serde(default)]
    pub delete_member_days: Option<String>,
    #[serde(default)]
    pub delete_message_seconds: Option<u64>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub integration_type: Option<u64>,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub members_removed: Option<u64>,
    #[serde(default)]
    pub role_name: Option<String>,
    #[serde(rename = "type", default)]
    pub kind: Option<u64>,
    #[serde(default)]
    pub inviter_id: Option<String>,
    #[serde(default)]
    pub max_age: Option<u64>,
    #[serde(default)]
    pub max_uses: Option<u64>,
    #[serde(default)]
    pub temporary: Option<bool>,
    #[serde(default)]
    pub uses: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AuditLogEntry {
    #[serde(default)]
    pub id: Id,
    #[serde(default)]
    pub user_id: Option<Id>,
    #[serde(default)]
    pub target_id: Option<String>,
    #[serde(default)]
    pub action_type: u64,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub options: Option<AuditLogOptions>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub changes: Vec<AuditLogChange>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AuditLog {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub audit_log_entries: Vec<AuditLogEntry>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub users: Vec<User>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub webhooks: Vec<Webhook>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub threads: Vec<Channel>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Ban {
    #[serde(default)]
    pub user: User,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub moderator_id: Option<Id>,
    #[serde(default)]
    pub banned_at: Option<String>,
    #[serde(default)]
    pub expires_at: Option<String>,
}

/// Micup uygulama bilgisi (`GET /applications/@me` veya `/oauth2/applications/{id}/public`).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ApplicationInfo {
    #[serde(default)]
    pub id: Id,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub name: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub bot_public: bool,
    #[serde(default)]
    pub bot_require_code_grant: bool,
    #[serde(default)]
    pub verify_key: Option<String>,
    #[serde(default)]
    pub flags: Option<i64>,
    #[serde(default)]
    pub owner: Option<User>,
    #[serde(default)]
    pub bot: Option<User>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub redirect_uris: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub scopes: Vec<String>,
}

/// Kullanıcı profili içindeki ek veri (`UserProfileFullResponse.user_profile`).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct UserProfileData {
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub banner: Option<String>,
    #[serde(default)]
    pub accent_color: Option<u64>,
    #[serde(default)]
    pub pronouns: Option<String>,
}

/// Kullanıcı tam profil yanıtı (`GET /users/{id}/profile`).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct UserProfile {
    #[serde(default)]
    pub user: User,
    #[serde(default)]
    pub user_profile: Option<UserProfileData>,
    #[serde(default)]
    pub guild_member: Option<Member>,
    #[serde(default)]
    pub guild_member_profile: Option<Value>,
    #[serde(default)]
    pub profile_badges: Option<Value>,
    #[serde(default)]
    pub follower_count: Option<u64>,
    #[serde(default)]
    pub following_count: Option<u64>,
}

/// Sunucu keşif durumu (`GET /guilds/{id}/discovery`).
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct GuildDiscoveryStatus {
    #[serde(default)]
    pub application: Option<Value>,
    #[serde(default)]
    pub eligible: bool,
    #[serde(default)]
    pub min_member_count: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interaction::InteractionResponse;

    #[test]
    fn sticker_tags_accepts_string_array_and_null() {
        let s1: Sticker = serde_json::from_str(r#"{"id":"1","name":"spark","tags":"✨"}"#).unwrap();
        assert_eq!(s1.tags, vec!["✨"]);

        let s2: Sticker =
            serde_json::from_str(r#"{"id":"2","name":"multi","tags":"cat, dog, "}"#).unwrap();
        assert_eq!(s2.tags, vec!["cat", "dog"]);

        let s3: Sticker =
            serde_json::from_str(r#"{"id":"3","name":"arr","tags":["a","b"]}"#).unwrap();
        assert_eq!(s3.tags, vec!["a", "b"]);

        let s4: Sticker = serde_json::from_str(r#"{"id":"4","name":"nil","tags":null}"#).unwrap();
        assert!(s4.tags.is_empty());
    }

    #[test]
    fn defer_non_ephemeral_serializes_explicit_zero_flags() {
        let val = serde_json::to_value(InteractionResponse::defer(false)).unwrap();
        assert_eq!(val["type"], 5);
        assert_eq!(val["data"]["flags"], 0);

        let eph = serde_json::to_value(InteractionResponse::defer(true)).unwrap();
        assert_eq!(eph["data"]["flags"], 64);
    }
}
