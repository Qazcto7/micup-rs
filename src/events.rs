//! Micup Gateway Olayları (Typed Gateway Events).
//!
//! Ağ geçidinden gelen `MESSAGE_CREATE`, `INTERACTION_CREATE`, `READY`,
//! `VOICE_STATE_UPDATE` gibi olayları tür güvenli (type-safe) enum yapılarına dönüştürür.
//! Ayrıca 3B oda sahneleri, LiveKit ses/kamera akışları ve etkileşimler için `EventHandler`
//! arayüzünü ve tracing loglama altyapısını sağlar.

use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::{debug, trace, warn};

use crate::context::Context;
use crate::interaction::Interaction;
use crate::models::extra::{AuditLogEntry, Message, Sticker};
use crate::models::{Channel, Emoji, Guild, Id, Member, Role, User};
use crate::stage::{VoiceRoomEffect, VoiceRoomSeat, VoiceRoomStage};

/// Asenkron olay işleyici dönüş türü (`BoxFuture`).
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Profesyonel / yapısal botlar için genişletilmiş olay dinleyici arayüzü (Event Handler Trait).
///
/// Mevcut bot uygulamalarının derlemesini bozmamak için tüm metotlar varsayılan
/// boş gövdeye (`Box::pin(async {})`) sahiptir.
pub trait EventHandler: Send + Sync + 'static {
    /// Gateway bağlantısı kurulup bot oturumu hazır olduğunda tetiklenir (`READY`).
    fn on_ready<'a>(&'a self, _ctx: Context, _ready: ReadyEvent) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Yeni bir sohbet mesajı gönderildiğinde tetiklenir (`MESSAGE_CREATE`).
    fn on_message<'a>(&'a self, _ctx: Context, _msg: Message) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Mevcut bir mesaj güncellendiğinde / düzenlendiğinde tetiklenir (`MESSAGE_UPDATE`).
    fn on_message_update<'a>(&'a self, _ctx: Context, _msg: Message) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Bir mesaj silindiğinde tetiklenir (`MESSAGE_DELETE`).
    fn on_message_delete<'a>(&'a self, _ctx: Context, _del: MessageDelete) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Birden fazla mesaj toplu silindiğinde tetiklenir (`MESSAGE_DELETE_BULK`).
    fn on_message_delete_bulk<'a>(
        &'a self,
        _ctx: Context,
        _bulk: MessageDeleteBulk,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Mesaja tepki (emoji) eklendiğinde tetiklenir (`MESSAGE_REACTION_ADD`).
    fn on_reaction_add<'a>(&'a self, _ctx: Context, _add: MessageReactionAdd) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Mesajdan tepki silindiğinde tetiklenir (`MESSAGE_REACTION_REMOVE`).
    fn on_reaction_remove<'a>(
        &'a self,
        _ctx: Context,
        _rem: MessageReactionRemove,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Slash komut, buton tıklaması veya modal gönderimi gibi etkileşimlerde tetiklenir (`INTERACTION_CREATE`).
    fn on_interaction<'a>(&'a self, _ctx: Context, _interaction: Interaction) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Bir kullanıcının ses veya kamera durumunda değişiklik olduğunda tetiklenir (`VOICE_STATE_UPDATE`).
    ///
    /// Mikrofon susturma (`self_mute`), sağırlaştırma (`self_deaf`) ve kamera (`self_video`) durumlarını içerir.
    fn on_voice_state<'a>(&'a self, _ctx: Context, _voice: VoiceState) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Ses sunucusu bağlantı ve LiveKit endpoint bilgisi geldiğinde tetiklenir (`VOICE_SERVER_UPDATE`).
    fn on_voice_server<'a>(&'a self, _ctx: Context, _vsu: VoiceServerUpdate) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// 3B Oda Sahnesi (Voice Room Stage) yapılandırması güncellendiğinde tetiklenir (`VOICE_ROOM_STAGE_UPDATE`).
    fn on_stage_update<'a>(&'a self, _ctx: Context, _stage: VoiceRoomStage) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// 3B odada tek seferlik sahne efekti (konfeti, spot ışığı, NPC hareketi) patlatıldığında tetiklenir.
    fn on_stage_effect<'a>(&'a self, _ctx: Context, _effect: VoiceRoomEffect) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// 3B Oda Sahnesi detaylı kanal olayı alındığında tetiklenir.
    fn on_voice_room_stage<'a>(
        &'a self,
        _ctx: Context,
        _update: VoiceRoomStageUpdate,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Yeni bir kanal oluşturulduğunda tetiklenir (`CHANNEL_CREATE`).
    fn on_channel_create<'a>(&'a self, _ctx: Context, _channel: Channel) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Bir kanal güncellendiğinde tetiklenir (`CHANNEL_UPDATE`).
    fn on_channel_update<'a>(&'a self, _ctx: Context, _channel: Channel) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Bir kanal silindiğinde tetiklenir (`CHANNEL_DELETE`).
    fn on_channel_delete<'a>(&'a self, _ctx: Context, _channel: Channel) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Yeni bir alt başlık (thread) oluşturulduğunda tetiklenir (`THREAD_CREATE`).
    fn on_thread_create<'a>(&'a self, _ctx: Context, _thread: Channel) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Bir alt başlık (thread) güncellendiğinde tetiklenir (`THREAD_UPDATE`).
    fn on_thread_update<'a>(&'a self, _ctx: Context, _thread: Channel) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Bir alt başlık (thread) silindiğinde tetiklenir (`THREAD_DELETE`).
    fn on_thread_delete<'a>(&'a self, _ctx: Context, _thread: Channel) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Kanal webhook'ları güncellendiğinde tetiklenir (`WEBHOOKS_UPDATE`).
    fn on_webhooks_update<'a>(&'a self, _ctx: Context, _update: WebhooksUpdate) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Üye listesi yığını (`GUILD_MEMBERS_CHUNK`) alındığında tetiklenir.
    fn on_guild_members_chunk<'a>(
        &'a self,
        _ctx: Context,
        _chunk: GuildMembersChunk,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Bot yeni bir sunucuya katıldığında veya sunucu verisi yüklendiğinde tetiklenir (`GUILD_CREATE`).
    fn on_guild_create<'a>(&'a self, _ctx: Context, _guild: Guild) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucu ayarları güncellendiğinde tetiklenir (`GUILD_UPDATE`).
    fn on_guild_update<'a>(&'a self, _ctx: Context, _guild: Guild) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucu silindiğinde veya bot sunucudan çıkarıldığında tetiklenir (`GUILD_DELETE`).
    fn on_guild_delete<'a>(&'a self, _ctx: Context, _guild_id: Id) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucuya yeni bir üye katıldığında tetiklenir (`GUILD_MEMBER_ADD`).
    fn on_guild_member_add<'a>(&'a self, _ctx: Context, _member: Member) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucudaki bir üyenin rolleri veya profili güncellendiğinde tetiklenir (`GUILD_MEMBER_UPDATE`).
    fn on_guild_member_update<'a>(&'a self, _ctx: Context, _member: Member) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucudan bir üye ayrıldığında tetiklenir (`GUILD_MEMBER_REMOVE`).
    fn on_guild_member_remove<'a>(
        &'a self,
        _ctx: Context,
        _remove: GuildMemberRemove,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucuda yeni bir rol oluşturulduğunda tetiklenir (`GUILD_ROLE_CREATE`).
    fn on_guild_role_create<'a>(&'a self, _ctx: Context, _role: Role) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucuda bir rol güncellendiğinde tetiklenir (`GUILD_ROLE_UPDATE`).
    fn on_guild_role_update<'a>(&'a self, _ctx: Context, _role: Role) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucudan bir rol silindiğinde tetiklenir (`GUILD_ROLE_DELETE`).
    fn on_guild_role_delete<'a>(
        &'a self,
        _ctx: Context,
        _guild_id: Id,
        _role_id: Id,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucuda bir kullanıcı yasaklandığında tetiklenir (`GUILD_BAN_ADD`).
    fn on_guild_ban_add<'a>(&'a self, _ctx: Context, _ban: GuildBanEvent) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucuda bir kullanıcının yasağı kaldırıldığında tetiklenir (`GUILD_BAN_REMOVE`).
    fn on_guild_ban_remove<'a>(&'a self, _ctx: Context, _ban: GuildBanEvent) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucuda yeni bir denetim kaydı oluşturulduğunda tetiklenir (`GUILD_AUDIT_LOG_ENTRY_CREATE`).
    fn on_guild_audit_log_entry_create<'a>(
        &'a self,
        _ctx: Context,
        _entry: AuditLogEntryEvent,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Yeni bir davet oluşturulduğunda tetiklenir (`INVITE_CREATE`).
    fn on_invite_create<'a>(&'a self, _ctx: Context, _invite: InviteCreateEvent) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Bir davet silindiğinde tetiklenir (`INVITE_DELETE`).
    fn on_invite_delete<'a>(&'a self, _ctx: Context, _invite: InviteDeleteEvent) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucu emojileri güncellendiğinde tetiklenir (`GUILD_EMOJIS_UPDATE`).
    fn on_guild_emojis_update<'a>(
        &'a self,
        _ctx: Context,
        _update: GuildEmojisUpdate,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Sunucu çıkartmaları güncellendiğinde tetiklenir (`GUILD_STICKERS_UPDATE`).
    fn on_guild_stickers_update<'a>(
        &'a self,
        _ctx: Context,
        _update: GuildStickersUpdate,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// 3B ses odası koltukları değiştiğinde tetiklenir (`VOICE_ROOM_SEAT_UPDATE`).
    fn on_voice_room_seat_update<'a>(
        &'a self,
        _ctx: Context,
        _update: VoiceRoomSeatUpdate,
    ) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Gateway hatası (`op: 12`) alındığında tetiklenir.
    fn on_gateway_error<'a>(&'a self, _ctx: Context, _err: GatewayErrorEvent) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Oturum başarıyla devam ettirildiğinde tetiklenir (`RESUMED`).
    fn on_resumed<'a>(&'a self, _ctx: Context) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Kullanıcı bilgileri güncellendiğinde tetiklenir (`USER_UPDATE`).
    fn on_user_update<'a>(&'a self, _ctx: Context, _user: User) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Tüm ham ve tür güvenli Gateway olayları için genel yakalayıcı.
    fn on_event<'a>(&'a self, _ctx: Context, _event: Event) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// 3B Oda Sahnesi Güncelleme Olayı (`VOICE_ROOM_STAGE_UPDATE`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct VoiceRoomStageUpdate {
    #[serde(default)]
    pub channel_id: Id,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub stage: Option<VoiceRoomStage>,
}

/// 3B Oda Sahnesi Tek Seferlik Efekt Olayı (`VOICE_ROOM_STAGE_EFFECT`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoiceRoomStageEffectEvent {
    pub channel_id: Id,
    #[serde(default)]
    pub guild_id: Option<Id>,
    pub effect: VoiceRoomEffect,
}

/// Bir kullanıcının ses kanalındaki durumu (`VOICE_STATE_UPDATE`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VoiceState {
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub channel_id: Option<Id>,
    #[serde(default)]
    pub user_id: Id,
    #[serde(default)]
    pub connection_id: Option<String>,
    #[serde(default)]
    pub member: Option<Member>,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub soundboard_epoch: Option<u64>,
    #[serde(default)]
    pub deaf: bool,
    #[serde(default)]
    pub mute: bool,
    #[serde(default)]
    pub self_deaf: bool,
    #[serde(default)]
    pub self_mute: bool,
    #[serde(default)]
    pub self_video: bool,
    #[serde(default)]
    pub self_stream: bool,
    #[serde(default)]
    pub suppress: bool,
    #[serde(default)]
    pub p2p: Option<bool>,
    #[serde(default)]
    pub e2ee_capable: Option<bool>,
}

impl VoiceState {
    /// Kullanıcının kamerasının açık olup olmadığını döndürür (`self_video`).
    pub fn is_video_enabled(&self) -> bool {
        self.self_video
    }

    /// Kullanıcının sesinin kapalı olup olmadığını döndürür (`mute` veya `self_mute`).
    pub fn is_muted(&self) -> bool {
        self.mute || self.self_mute
    }

    /// Kullanıcının sağırlaştırılmış olup olmadığını döndürür (`deaf` veya `self_deaf`).
    pub fn is_deafened(&self) -> bool {
        self.deaf || self.self_deaf
    }
}

/// Mesaja tepki ekleme olayı (`MESSAGE_REACTION_ADD`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MessageReactionAdd {
    pub user_id: Id,
    pub channel_id: Id,
    pub message_id: Id,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub member: Option<Member>,
    pub emoji: Emoji,
}

/// Mesajdan tepki silme olayı (`MESSAGE_REACTION_REMOVE`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MessageReactionRemove {
    pub user_id: Id,
    pub channel_id: Id,
    pub message_id: Id,
    #[serde(default)]
    pub guild_id: Option<Id>,
    pub emoji: Emoji,
}

/// Mesaj silinme olayı (`MESSAGE_DELETE`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MessageDelete {
    pub id: Id,
    pub channel_id: Id,
    #[serde(default)]
    pub guild_id: Option<Id>,
}

/// Sunucudan üye ayrılma olayı (`GUILD_MEMBER_REMOVE`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GuildMemberRemove {
    pub guild_id: Id,
    pub user: User,
}

/// Ses sunucusu bağlantı izni olayı (`VOICE_SERVER_UPDATE`).
///
/// Bot ses kanalına katıldığında Micup bu olayla LiveKit sunucu adresini (`endpoint`)
/// ve bağlantı anahtarını (`token`) bota iletir.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VoiceServerUpdate {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub connection_id: String,
    #[serde(default)]
    pub channel_id: Id,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub e2ee_key: Option<String>,
    #[serde(default)]
    pub p2p: Option<bool>,
    #[serde(default)]
    pub ice_servers: Option<Vec<Value>>,
}

impl VoiceServerUpdate {
    /// LiveKit sunucu uç noktasını (URL) döndürür.
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// HTTP/HTTPS tabanlı Micup uç noktasını LiveKit WebSocket (`wss://` / `ws://`) URL'sine normalleştirir.
    pub fn normalized_wss_endpoint(&self) -> String {
        let trimmed = self.endpoint.trim();
        if let Some(rest) = trimmed.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = trimmed.strip_prefix("http://") {
            format!("ws://{rest}")
        } else if trimmed.starts_with("wss://") || trimmed.starts_with("ws://") {
            trimmed.to_string()
        } else if trimmed.is_empty() {
            String::new()
        } else {
            format!("wss://{trimmed}")
        }
    }

    /// LiveKit bağlantı anahtarını (JWT token) döndürür.
    pub fn token(&self) -> &str {
        &self.token
    }
}

/// Toplu mesaj silme olayı (`MESSAGE_DELETE_BULK`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MessageDeleteBulk {
    #[serde(default)]
    pub ids: Vec<Id>,
    #[serde(default)]
    pub channel_id: Id,
    #[serde(default)]
    pub guild_id: Option<Id>,
}

/// Yasaklama / yasak kaldırma olayı (`GUILD_BAN_ADD` / `GUILD_BAN_REMOVE`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GuildBanEvent {
    #[serde(default)]
    pub guild_id: Id,
    #[serde(default)]
    pub user: User,
}

/// Denetim kaydı oluşturma olayı (`GUILD_AUDIT_LOG_ENTRY_CREATE`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AuditLogEntryEvent {
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(flatten)]
    pub entry: AuditLogEntry,
}

/// Davet oluşturma olayı (`INVITE_CREATE`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct InviteCreateEvent {
    #[serde(default)]
    pub channel_id: Id,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub inviter: Option<User>,
    #[serde(default)]
    pub max_age: Option<u64>,
    #[serde(default)]
    pub max_uses: Option<u64>,
    #[serde(default)]
    pub temporary: bool,
    #[serde(default)]
    pub uses: Option<u64>,
}

/// Davet silme olayı (`INVITE_DELETE`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct InviteDeleteEvent {
    #[serde(default)]
    pub channel_id: Id,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub code: String,
}

/// Sunucu emojileri güncelleme olayı (`GUILD_EMOJIS_UPDATE`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GuildEmojisUpdate {
    #[serde(default)]
    pub guild_id: Id,
    #[serde(default)]
    pub emojis: Vec<Emoji>,
}

/// Sunucu çıkartmaları güncelleme olayı (`GUILD_STICKERS_UPDATE`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GuildStickersUpdate {
    #[serde(default)]
    pub guild_id: Id,
    #[serde(default)]
    pub stickers: Vec<Sticker>,
}

/// Kanal webhook güncelleme olayı (`WEBHOOKS_UPDATE`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WebhooksUpdate {
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub channel_id: Id,
}

/// 3B ses odası koltuk güncellemesi (`VOICE_ROOM_SEAT_UPDATE`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceRoomSeatUpdate {
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub channel_id: Id,
    #[serde(default)]
    pub seq: u64,
    #[serde(default)]
    pub seats: Vec<VoiceRoomSeat>,
}

/// Üye listesi yığını (`GUILD_MEMBERS_CHUNK`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GuildMembersChunk {
    #[serde(default)]
    pub guild_id: Id,
    #[serde(default)]
    pub members: Vec<Member>,
    #[serde(default)]
    pub chunk_index: u32,
    #[serde(default)]
    pub chunk_count: u32,
    #[serde(default)]
    pub nonce: Option<String>,
}

/// Micup Gateway hatası (`Opcode 12: GATEWAY_ERROR`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GatewayErrorEvent {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub guild_id: Option<Id>,
    #[serde(default)]
    pub channel_id: Option<Id>,
    #[serde(default)]
    pub connection_id: Option<String>,
}

/// Ağ geçidi bağlantısı kurulduğunda gelen `READY` paketi.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ReadyEvent {
    pub v: u64,
    pub user: User,
    pub session_id: String,
    #[serde(default)]
    pub resume_gateway_url: Option<String>,
    #[serde(default)]
    pub guilds: Vec<serde_json::Value>,
}

/// Tür güvenli Gateway Olayı.
#[derive(Clone, Debug)]
pub enum Event {
    Ready(ReadyEvent),
    Resumed,
    MessageCreate(Message),
    MessageUpdate(Message),
    MessageDelete(MessageDelete),
    MessageDeleteBulk(MessageDeleteBulk),
    MessageReactionAdd(MessageReactionAdd),
    MessageReactionRemove(MessageReactionRemove),
    InteractionCreate(Interaction),
    GuildCreate(Guild),
    GuildUpdate(Guild),
    GuildDelete(Id),
    GuildMemberAdd(Member),
    GuildMemberUpdate(Member),
    GuildMemberRemove(GuildMemberRemove),
    GuildMembersChunk(GuildMembersChunk),
    GuildRoleCreate(Role),
    GuildRoleUpdate(Role),
    GuildRoleDelete {
        guild_id: Id,
        role_id: Id,
    },
    GuildBanAdd(GuildBanEvent),
    GuildBanRemove(GuildBanEvent),
    GuildAuditLogEntryCreate(AuditLogEntryEvent),
    InviteCreate(InviteCreateEvent),
    InviteDelete(InviteDeleteEvent),
    GuildEmojisUpdate(GuildEmojisUpdate),
    GuildStickersUpdate(GuildStickersUpdate),
    WebhooksUpdate(WebhooksUpdate),
    ChannelCreate(Channel),
    ChannelUpdate(Channel),
    ChannelDelete(Channel),
    ThreadCreate(Channel),
    ThreadUpdate(Channel),
    ThreadDelete(Channel),
    VoiceStateUpdate(VoiceState),
    VoiceServerUpdate(VoiceServerUpdate),
    VoiceRoomStageUpdate(VoiceRoomStageUpdate),
    VoiceRoomSeatUpdate(VoiceRoomSeatUpdate),
    GatewayError(GatewayErrorEvent),
    UserUpdate(User),
    /// Henüz özel olarak türleştirilmemiş veya platforma özgü diğer olaylar.
    Unknown {
        name: String,
        data: Value,
    },
}

impl Event {
    /// Olayın adını veya tipini metin olarak döndürür.
    pub fn name(&self) -> &str {
        match self {
            Event::Ready(_) => "READY",
            Event::Resumed => "RESUMED",
            Event::MessageCreate(_) => "MESSAGE_CREATE",
            Event::MessageUpdate(_) => "MESSAGE_UPDATE",
            Event::MessageDelete(_) => "MESSAGE_DELETE",
            Event::MessageDeleteBulk(_) => "MESSAGE_DELETE_BULK",
            Event::MessageReactionAdd(_) => "MESSAGE_REACTION_ADD",
            Event::MessageReactionRemove(_) => "MESSAGE_REACTION_REMOVE",
            Event::InteractionCreate(_) => "INTERACTION_CREATE",
            Event::GuildCreate(_) => "GUILD_CREATE",
            Event::GuildUpdate(_) => "GUILD_UPDATE",
            Event::GuildDelete(_) => "GUILD_DELETE",
            Event::GuildMemberAdd(_) => "GUILD_MEMBER_ADD",
            Event::GuildMemberUpdate(_) => "GUILD_MEMBER_UPDATE",
            Event::GuildMemberRemove(_) => "GUILD_MEMBER_REMOVE",
            Event::GuildMembersChunk(_) => "GUILD_MEMBERS_CHUNK",
            Event::GuildRoleCreate(_) => "GUILD_ROLE_CREATE",
            Event::GuildRoleUpdate(_) => "GUILD_ROLE_UPDATE",
            Event::GuildRoleDelete { .. } => "GUILD_ROLE_DELETE",
            Event::GuildBanAdd(_) => "GUILD_BAN_ADD",
            Event::GuildBanRemove(_) => "GUILD_BAN_REMOVE",
            Event::GuildAuditLogEntryCreate(_) => "GUILD_AUDIT_LOG_ENTRY_CREATE",
            Event::InviteCreate(_) => "INVITE_CREATE",
            Event::InviteDelete(_) => "INVITE_DELETE",
            Event::GuildEmojisUpdate(_) => "GUILD_EMOJIS_UPDATE",
            Event::GuildStickersUpdate(_) => "GUILD_STICKERS_UPDATE",
            Event::WebhooksUpdate(_) => "WEBHOOKS_UPDATE",
            Event::ChannelCreate(_) => "CHANNEL_CREATE",
            Event::ChannelUpdate(_) => "CHANNEL_UPDATE",
            Event::ChannelDelete(_) => "CHANNEL_DELETE",
            Event::ThreadCreate(_) => "THREAD_CREATE",
            Event::ThreadUpdate(_) => "THREAD_UPDATE",
            Event::ThreadDelete(_) => "THREAD_DELETE",
            Event::VoiceStateUpdate(_) => "VOICE_STATE_UPDATE",
            Event::VoiceServerUpdate(_) => "VOICE_SERVER_UPDATE",
            Event::VoiceRoomStageUpdate(_) => "VOICE_ROOM_STAGE_UPDATE",
            Event::VoiceRoomSeatUpdate(_) => "VOICE_ROOM_SEAT_UPDATE",
            Event::GatewayError(_) => "GATEWAY_ERROR",
            Event::UserUpdate(_) => "USER_UPDATE",
            Event::Unknown { name, .. } => name.as_str(),
        }
    }

    /// Olayın bir ses veya kamera durumu güncellemesi olup olmadığını kontrol eder.
    pub fn voice_state(&self) -> Option<&VoiceState> {
        match self {
            Event::VoiceStateUpdate(ref vs) => Some(vs),
            _ => None,
        }
    }

    /// Olayın bir LiveKit ses sunucusu güncellemesi olup olmadığını kontrol eder.
    pub fn voice_server(&self) -> Option<&VoiceServerUpdate> {
        match self {
            Event::VoiceServerUpdate(ref vsu) => Some(vsu),
            _ => None,
        }
    }

    /// Olayın bir etkileşim (Interaction) olup olmadığını kontrol eder.
    pub fn interaction(&self) -> Option<&Interaction> {
        match self {
            Event::InteractionCreate(ref inter) => Some(inter),
            _ => None,
        }
    }

    /// Olay adı ve ham JSON verisinden tür güvenli `Event` nesnesi üretir.
    ///
    /// Olay akışı `tracing::debug` ve `tracing::trace` makroları kullanılarak detaylıca kaydedilir.
    pub fn parse(name: &str, data: Value) -> Self {
        trace!(event = %name, "Gateway olayı alınıyor ve ayrıştırılıyor");
        match name {
            "READY" => {
                debug!("Gateway READY olayı ayrıştırılıyor");
                serde_json::from_value::<ReadyEvent>(data.clone())
                    .map(|ev| {
                        trace!(username = %ev.user.username, session_id = %ev.session_id, "READY başarıyla ayrıştırıldı");
                        Event::Ready(ev)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "READY JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "RESUMED" => {
                debug!("Gateway RESUMED olayı alındı");
                Event::Resumed
            }
            "MESSAGE_CREATE" => {
                debug!("MESSAGE_CREATE olayı ayrıştırılıyor");
                serde_json::from_value::<Message>(data.clone())
                    .map(|msg| {
                        trace!(message_id = %msg.id, "MESSAGE_CREATE başarıyla ayrıştırıldı");
                        Event::MessageCreate(msg)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "MESSAGE_CREATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "MESSAGE_UPDATE" => {
                debug!("MESSAGE_UPDATE olayı ayrıştırılıyor");
                serde_json::from_value::<Message>(data.clone())
                    .map(|msg| {
                        trace!(message_id = %msg.id, "MESSAGE_UPDATE başarıyla ayrıştırıldı");
                        Event::MessageUpdate(msg)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "MESSAGE_UPDATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "MESSAGE_DELETE" => {
                debug!("MESSAGE_DELETE olayı ayrıştırılıyor");
                serde_json::from_value::<MessageDelete>(data.clone())
                    .map(|del| {
                        trace!(message_id = %del.id, channel_id = %del.channel_id, "MESSAGE_DELETE başarıyla ayrıştırıldı");
                        Event::MessageDelete(del)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "MESSAGE_DELETE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "MESSAGE_REACTION_ADD" => {
                debug!("MESSAGE_REACTION_ADD olayı ayrıştırılıyor");
                serde_json::from_value::<MessageReactionAdd>(data.clone())
                    .map(|add| {
                        trace!(user_id = %add.user_id, message_id = %add.message_id, "MESSAGE_REACTION_ADD başarıyla ayrıştırıldı");
                        Event::MessageReactionAdd(add)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "MESSAGE_REACTION_ADD JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "MESSAGE_REACTION_REMOVE" => {
                debug!("MESSAGE_REACTION_REMOVE olayı ayrıştırılıyor");
                serde_json::from_value::<MessageReactionRemove>(data.clone())
                    .map(|rem| {
                        trace!(user_id = %rem.user_id, message_id = %rem.message_id, "MESSAGE_REACTION_REMOVE başarıyla ayrıştırıldı");
                        Event::MessageReactionRemove(rem)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "MESSAGE_REACTION_REMOVE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "INTERACTION_CREATE" => {
                debug!("INTERACTION_CREATE olayı ayrıştırılıyor");
                serde_json::from_value::<Interaction>(data.clone())
                    .map(|interaction| {
                        trace!(interaction_id = %interaction.id, kind = ?interaction.kind, "INTERACTION_CREATE başarıyla ayrıştırıldı");
                        Event::InteractionCreate(interaction)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "INTERACTION_CREATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "GUILD_CREATE" => {
                debug!("GUILD_CREATE olayı ayrıştırılıyor");
                let normalized = normalize_guild_payload(data.clone());
                serde_json::from_value::<Guild>(normalized)
                    .map(|guild| {
                        trace!(guild_id = %guild.id, guild_name = %guild.name, "GUILD_CREATE başarıyla ayrıştırıldı");
                        Event::GuildCreate(guild)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "GUILD_CREATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "GUILD_UPDATE" => {
                debug!("GUILD_UPDATE olayı ayrıştırılıyor");
                let normalized = normalize_guild_payload(data.clone());
                serde_json::from_value::<Guild>(normalized)
                    .map(|guild| {
                        trace!(guild_id = %guild.id, guild_name = %guild.name, "GUILD_UPDATE başarıyla ayrıştırıldı");
                        Event::GuildUpdate(guild)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "GUILD_UPDATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "GUILD_DELETE" => {
                debug!("GUILD_DELETE olayı ayrıştırılıyor");
                if let Some(id_val) = data
                    .get("id")
                    .and_then(|v| v.as_str())
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| data.get("id").and_then(|v| v.as_u64()))
                {
                    trace!(guild_id = id_val, "GUILD_DELETE başarıyla ayrıştırıldı");
                    Event::GuildDelete(Id(id_val))
                } else {
                    warn!("GUILD_DELETE id alanı bulunamadı");
                    Event::Unknown {
                        name: name.to_string(),
                        data,
                    }
                }
            }
            "GUILD_MEMBER_ADD" => {
                debug!("GUILD_MEMBER_ADD olayı ayrıştırılıyor");
                serde_json::from_value::<Member>(data.clone())
                    .map(|member| {
                        trace!("GUILD_MEMBER_ADD başarıyla ayrıştırıldı");
                        Event::GuildMemberAdd(member)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "GUILD_MEMBER_ADD JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "GUILD_MEMBER_UPDATE" => {
                debug!("GUILD_MEMBER_UPDATE olayı ayrıştırılıyor");
                serde_json::from_value::<Member>(data.clone())
                    .map(|member| {
                        trace!("GUILD_MEMBER_UPDATE başarıyla ayrıştırıldı");
                        Event::GuildMemberUpdate(member)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "GUILD_MEMBER_UPDATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "GUILD_MEMBER_REMOVE" => {
                debug!("GUILD_MEMBER_REMOVE olayı ayrıştırılıyor");
                serde_json::from_value::<GuildMemberRemove>(data.clone())
                    .map(|gmr| {
                        trace!(guild_id = %gmr.guild_id, user_id = %gmr.user.id, "GUILD_MEMBER_REMOVE başarıyla ayrıştırıldı");
                        Event::GuildMemberRemove(gmr)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "GUILD_MEMBER_REMOVE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "GUILD_ROLE_CREATE" => {
                debug!("GUILD_ROLE_CREATE olayı ayrıştırılıyor");
                let role_val = data.get("role").unwrap_or(&data);
                serde_json::from_value::<Role>(role_val.clone())
                    .map(|role| {
                        trace!(role_id = %role.id, role_name = %role.name, "GUILD_ROLE_CREATE başarıyla ayrıştırıldı");
                        Event::GuildRoleCreate(role)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "GUILD_ROLE_CREATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "GUILD_ROLE_UPDATE" => {
                debug!("GUILD_ROLE_UPDATE olayı ayrıştırılıyor");
                let role_val = data.get("role").unwrap_or(&data);
                serde_json::from_value::<Role>(role_val.clone())
                    .map(|role| {
                        trace!(role_id = %role.id, role_name = %role.name, "GUILD_ROLE_UPDATE başarıyla ayrıştırıldı");
                        Event::GuildRoleUpdate(role)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "GUILD_ROLE_UPDATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "GUILD_ROLE_DELETE" => {
                debug!("GUILD_ROLE_DELETE olayı ayrıştırılıyor");
                #[derive(Deserialize)]
                struct Payload {
                    guild_id: Id,
                    role_id: Id,
                }
                serde_json::from_value::<Payload>(data.clone())
                    .map(|p| Event::GuildRoleDelete {
                        guild_id: p.guild_id,
                        role_id: p.role_id,
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "GUILD_ROLE_DELETE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "MESSAGE_DELETE_BULK" => serde_json::from_value::<MessageDeleteBulk>(data.clone())
                .map(Event::MessageDeleteBulk)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "GUILD_BAN_ADD" => serde_json::from_value::<GuildBanEvent>(data.clone())
                .map(Event::GuildBanAdd)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "GUILD_BAN_REMOVE" => serde_json::from_value::<GuildBanEvent>(data.clone())
                .map(Event::GuildBanRemove)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "GUILD_AUDIT_LOG_ENTRY_CREATE" => {
                serde_json::from_value::<AuditLogEntryEvent>(data.clone())
                    .map(Event::GuildAuditLogEntryCreate)
                    .unwrap_or_else(|_| Event::Unknown {
                        name: name.to_string(),
                        data,
                    })
            }
            "INVITE_CREATE" => serde_json::from_value::<InviteCreateEvent>(data.clone())
                .map(Event::InviteCreate)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "INVITE_DELETE" => serde_json::from_value::<InviteDeleteEvent>(data.clone())
                .map(Event::InviteDelete)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "GUILD_EMOJIS_UPDATE" => serde_json::from_value::<GuildEmojisUpdate>(data.clone())
                .map(Event::GuildEmojisUpdate)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "GUILD_STICKERS_UPDATE" => serde_json::from_value::<GuildStickersUpdate>(data.clone())
                .map(Event::GuildStickersUpdate)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "WEBHOOKS_UPDATE" => serde_json::from_value::<WebhooksUpdate>(data.clone())
                .map(Event::WebhooksUpdate)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "GUILD_MEMBERS_CHUNK" => serde_json::from_value::<GuildMembersChunk>(data.clone())
                .map(Event::GuildMembersChunk)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "THREAD_CREATE" => serde_json::from_value::<Channel>(data.clone())
                .map(Event::ThreadCreate)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "THREAD_UPDATE" => serde_json::from_value::<Channel>(data.clone())
                .map(Event::ThreadUpdate)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "THREAD_DELETE" => serde_json::from_value::<Channel>(data.clone())
                .map(Event::ThreadDelete)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "CHANNEL_CREATE" => {
                debug!("CHANNEL_CREATE olayı ayrıştırılıyor");
                serde_json::from_value::<Channel>(data.clone())
                    .map(|channel| {
                        trace!(channel_id = %channel.id, "CHANNEL_CREATE başarıyla ayrıştırıldı");
                        Event::ChannelCreate(channel)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "CHANNEL_CREATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "CHANNEL_UPDATE" => {
                debug!("CHANNEL_UPDATE olayı ayrıştırılıyor");
                serde_json::from_value::<Channel>(data.clone())
                    .map(|channel| {
                        trace!(channel_id = %channel.id, "CHANNEL_UPDATE başarıyla ayrıştırıldı");
                        Event::ChannelUpdate(channel)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "CHANNEL_UPDATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "CHANNEL_DELETE" => {
                debug!("CHANNEL_DELETE olayı ayrıştırılıyor");
                serde_json::from_value::<Channel>(data.clone())
                    .map(|channel| {
                        trace!(channel_id = %channel.id, "CHANNEL_DELETE başarıyla ayrıştırıldı");
                        Event::ChannelDelete(channel)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "CHANNEL_DELETE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "VOICE_STATE_UPDATE" => {
                debug!("VOICE_STATE_UPDATE ses/kamera durum olayı ayrıştırılıyor");
                serde_json::from_value::<VoiceState>(data.clone())
                    .map(|vs| {
                        trace!(
                            user_id = %vs.user_id,
                            self_video = vs.self_video,
                            self_mute = vs.self_mute,
                            self_deaf = vs.self_deaf,
                            "VOICE_STATE_UPDATE ses ve kamera durumu başarıyla ayrıştırıldı"
                        );
                        Event::VoiceStateUpdate(vs)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "VOICE_STATE_UPDATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "VOICE_SERVER_UPDATE" => {
                debug!("VOICE_SERVER_UPDATE LiveKit ses sunucusu bağlantı olayı ayrıştırılıyor");
                serde_json::from_value::<VoiceServerUpdate>(data.clone())
                    .map(|vsu| {
                        trace!(
                            channel_id = %vsu.channel_id,
                            endpoint = %vsu.endpoint,
                            "VOICE_SERVER_UPDATE LiveKit uç noktası başarıyla ayrıştırıldı"
                        );
                        Event::VoiceServerUpdate(vsu)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "VOICE_SERVER_UPDATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            "VOICE_ROOM_STAGE_UPDATE" => serde_json::from_value::<VoiceRoomStageUpdate>(data.clone())
                .map(Event::VoiceRoomStageUpdate)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "VOICE_ROOM_SEAT_UPDATE" => serde_json::from_value::<VoiceRoomSeatUpdate>(data.clone())
                .map(Event::VoiceRoomSeatUpdate)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "GATEWAY_ERROR" => serde_json::from_value::<GatewayErrorEvent>(data.clone())
                .map(Event::GatewayError)
                .unwrap_or_else(|_| Event::Unknown {
                    name: name.to_string(),
                    data,
                }),
            "STAGE_INSTANCE_CREATE"
            | "STAGE_INSTANCE_UPDATE"
            | "STAGE_INSTANCE_DELETE" => {
                debug!(event = %name, "3B Oda Sahnesi (Voice Room Stage) olayı alındı");
                trace!(event = %name, payload = ?data, "3B sahne güncelleme verisi");
                Event::Unknown {
                    name: name.to_string(),
                    data,
                }
            }
            "USER_UPDATE" => {
                debug!("USER_UPDATE olayı ayrıştırılıyor");
                serde_json::from_value::<User>(data.clone())
                    .map(|user| {
                        trace!(user_id = %user.id, username = %user.username, "USER_UPDATE başarıyla ayrıştırıldı");
                        Event::UserUpdate(user)
                    })
                    .unwrap_or_else(|err| {
                        warn!(error = %err, "USER_UPDATE JSON ayrıştırma hatası");
                        Event::Unknown {
                            name: name.to_string(),
                            data,
                        }
                    })
            }
            _ => {
                debug!(event = %name, "Bilinmeyen veya henüz özel türleştirilmemiş olay");
                Event::Unknown {
                    name: name.to_string(),
                    data,
                }
            }
        }
    }
}

/// Fluxer `GUILD_CREATE` / `GUILD_UPDATE` paketlerinde `properties` alt nesnesindeki alanları
/// (eğer üst düzeyde yoksa) üst seviyeye kopyalar.
fn normalize_guild_payload(mut data: Value) -> Value {
    if let Some(obj) = data.as_object_mut() {
        if let Some(props) = obj.get("properties").and_then(|v| v.as_object()).cloned() {
            for (k, v) in props {
                obj.entry(k).or_insert(v);
            }
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_voice_state_flags_and_helpers() {
        let vs = VoiceState {
            guild_id: Some(Id(12345)),
            channel_id: Some(Id(67890)),
            user_id: Id(11111),
            connection_id: Some("conn_abc".to_string()),
            member: None,
            session_id: "sess_voice".to_string(),
            soundboard_epoch: None,
            deaf: false,
            mute: false,
            self_deaf: true,
            self_mute: false,
            self_video: true,
            self_stream: false,
            suppress: false,
            p2p: None,
            e2ee_capable: None,
        };

        assert!(vs.is_video_enabled());
        assert!(!vs.is_muted());
        assert!(vs.is_deafened());
    }

    #[test]
    fn test_voice_server_update_helpers() {
        let vsu = VoiceServerUpdate {
            token: "livekit_jwt_token".to_string(),
            endpoint: "wss://livekit.micup.gg".to_string(),
            connection_id: "conn_123".to_string(),
            channel_id: Id(9999),
            guild_id: Some(Id(8888)),
            e2ee_key: None,
            p2p: None,
            ice_servers: None,
        };

        assert_eq!(vsu.endpoint(), "wss://livekit.micup.gg");
        assert_eq!(vsu.token(), "livekit_jwt_token");
    }

    #[test]
    fn test_stage_update_models_serde() {
        let update = VoiceRoomStageUpdate {
            channel_id: Id(1234),
            guild_id: Some(Id(5678)),
            stage: Some(VoiceRoomStage::default()),
        };

        let json = serde_json::to_string(&update).expect("Serileştirme hatası");
        let parsed: VoiceRoomStageUpdate = serde_json::from_str(&json).expect("Ayrıştırma hatası");
        assert_eq!(parsed.channel_id, Id(1234));
        assert!(parsed.stage.is_some());
    }

    #[test]
    fn test_event_parse_with_tracing() {
        let vs_json = serde_json::json!({
            "guild_id": "100",
            "channel_id": "200",
            "user_id": "300",
            "session_id": "sess_1",
            "self_video": true,
            "self_mute": true,
            "self_deaf": false
        });

        let ev = Event::parse("VOICE_STATE_UPDATE", vs_json);
        assert_eq!(ev.name(), "VOICE_STATE_UPDATE");
        let vs = ev.voice_state().expect("VoiceStateUpdate bekleniyordu");
        assert!(vs.is_video_enabled());
        assert!(vs.is_muted());

        let unknown_ev = Event::parse("VOICE_ROOM_STAGE_UPDATE", serde_json::json!({"v": 1}));
        assert_eq!(unknown_ev.name(), "VOICE_ROOM_STAGE_UPDATE");
    }

    struct CustomTestHandler;
    impl EventHandler for CustomTestHandler {}

    #[test]
    fn test_event_handler_trait_default_implementations() {
        let handler = CustomTestHandler;
        let _ = &handler;
    }

    #[test]
    fn test_event_parse_guild_roles_audit_log_and_gateway_error() {
        // GUILD_ROLE_CREATE / UPDATE Micup'tan { guild_id, role: { ... } } yapısında gelir
        let role_create_ev = Event::parse(
            "GUILD_ROLE_CREATE",
            serde_json::json!({
                "guild_id": "111",
                "role": {
                    "id": "222",
                    "name": "Moderatör",
                    "color": 16711680,
                    "permissions": "8"
                }
            }),
        );
        match role_create_ev {
            Event::GuildRoleCreate(role) => {
                assert_eq!(role.id.get(), 222);
                assert_eq!(role.name, "Moderatör");
            }
            other => panic!("GuildRoleCreate bekleniyordu: {:?}", other),
        }

        let role_del_ev = Event::parse(
            "GUILD_ROLE_DELETE",
            serde_json::json!({
                "guild_id": "111",
                "role_id": "222"
            }),
        );
        match role_del_ev {
            Event::GuildRoleDelete { guild_id, role_id } => {
                assert_eq!(guild_id.get(), 111);
                assert_eq!(role_id.get(), 222);
            }
            other => panic!("GuildRoleDelete bekleniyordu: {:?}", other),
        }

        let audit_ev = Event::parse(
            "GUILD_AUDIT_LOG_ENTRY_CREATE",
            serde_json::json!({
                "id": "900",
                "guild_id": "111",
                "action_type": 22,
                "user_id": "10",
                "target_id": "20",
                "reason": "Kural ihlali"
            }),
        );
        match audit_ev {
            Event::GuildAuditLogEntryCreate(entry) => {
                assert_eq!(entry.entry.id.get(), 900);
                assert_eq!(entry.guild_id.map(|g| g.get()), Some(111));
                assert_eq!(entry.entry.action_type, 22);
                assert_eq!(entry.entry.reason.as_deref(), Some("Kural ihlali"));
            }
            other => panic!("GuildAuditLogEntryCreate bekleniyordu: {:?}", other),
        }

        let err_ev = Event::parse(
            "GATEWAY_ERROR",
            serde_json::json!({
                "code": "VOICE_CHANNEL_FULL",
                "message": "Kanal dolu",
                "guild_id": "111",
                "channel_id": "333"
            }),
        );
        match err_ev {
            Event::GatewayError(err) => {
                assert_eq!(err.code, "VOICE_CHANNEL_FULL");
                assert_eq!(err.guild_id.map(|g| g.get()), Some(111));
                assert_eq!(err.channel_id.map(|c| c.get()), Some(333));
            }
            other => panic!("GatewayError bekleniyordu: {:?}", other),
        }

        let seat_ev = Event::parse(
            "VOICE_ROOM_SEAT_UPDATE",
            serde_json::json!({
                "guild_id": "111",
                "channel_id": "333",
                "seq": 4,
                "seats": [{ "seat": "podium_1", "user_id": "555" }]
            }),
        );
        match seat_ev {
            Event::VoiceRoomSeatUpdate(s) => {
                assert_eq!(s.seq, 4);
                assert_eq!(s.seats.len(), 1);
                assert_eq!(s.seats[0].seat, "podium_1");
            }
            other => panic!("VoiceRoomSeatUpdate bekleniyordu: {:?}", other),
        }

        let bulk_ev = Event::parse(
            "MESSAGE_DELETE_BULK",
            serde_json::json!({
                "ids": ["1", "2"],
                "channel_id": "444",
                "guild_id": "111"
            }),
        );
        match bulk_ev {
            Event::MessageDeleteBulk(b) => {
                assert_eq!(b.ids.len(), 2);
                assert_eq!(b.channel_id.get(), 444);
            }
            other => panic!("MessageDeleteBulk bekleniyordu: {:?}", other),
        }
    }

    #[test]
    fn test_guild_create_properties_normalization_and_wss_endpoint() {
        let guild_ev = Event::parse(
            "GUILD_CREATE",
            serde_json::json!({
                "id": "700",
                "properties": {
                    "name": "Micup Topluluğu",
                    "owner_id": "42",
                    "preferred_locale": "tr-TR"
                },
                "member_count": 15
            }),
        );
        match guild_ev {
            Event::GuildCreate(g) => {
                assert_eq!(g.id.get(), 700);
                assert_eq!(g.name, "Micup Topluluğu");
                assert_eq!(g.owner_id.map(|id| id.get()), Some(42));
                assert_eq!(g.preferred_locale.as_deref(), Some("tr-TR"));
            }
            other => panic!("GuildCreate bekleniyordu: {:?}", other),
        }

        let vsu = VoiceServerUpdate {
            endpoint: "https://sfu.micup.gg".to_string(),
            ..Default::default()
        };
        assert_eq!(vsu.normalized_wss_endpoint(), "wss://sfu.micup.gg");

        let vsu_local = VoiceServerUpdate {
            endpoint: "http://127.0.0.1:7880".to_string(),
            ..Default::default()
        };
        assert_eq!(vsu_local.normalized_wss_endpoint(), "ws://127.0.0.1:7880");
    }
}
