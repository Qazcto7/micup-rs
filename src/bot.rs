//! Yüksek Seviyeli Bot Çatısı (Bot Framework & Runner).
//!
//! Hem hızlı kodlama (vibe coding) hem de yapısal mimari (structured hand-crafted code)
//! geliştirenler için sıfır boilerplate ile tam donanımlı Micup bot motoru.
//!
//! Tokio görev döngüsü ve `GatewayRunner` ile asenkron ağ geçidi yaşam döngüsünü yönetir.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;

use crate::client::Client;
use crate::context::Context;
use crate::error::MicupError;
use crate::events::{Event, ReadyEvent, VoiceServerUpdate, VoiceState};
pub use crate::events::{BoxFuture, EventHandler};
use crate::gateway::Shard;
use crate::intents::Intents;
use crate::interaction::{Interaction, InteractionType};
use crate::models::Message;
use crate::voice::VoiceManager;

type ReadyHandler = Box<dyn Fn(Context, ReadyEvent) -> BoxFuture<'static, ()> + Send + Sync>;
type MessageHandler = Box<dyn Fn(Context, Message) -> BoxFuture<'static, ()> + Send + Sync>;
type InteractionHandler = Box<dyn Fn(Context, Interaction) -> BoxFuture<'static, ()> + Send + Sync>;
type VoiceStateHandler = Box<dyn Fn(Context, VoiceState) -> BoxFuture<'static, ()> + Send + Sync>;
type VoiceServerHandler =
    Box<dyn Fn(Context, VoiceServerUpdate) -> BoxFuture<'static, ()> + Send + Sync>;
type EventHandlerFn = Box<dyn Fn(Context, Event) -> BoxFuture<'static, ()> + Send + Sync>;

/// Tokio tabanlı ağ geçidi (Gateway) görev döngüsünü yöneten ve yürüten çalıştırıcı (Gateway Runner).
pub struct GatewayRunner {
    shard: Shard,
    context: Context,
}

impl GatewayRunner {
    /// Yeni bir `GatewayRunner` örneği oluşturur ve token doğrulamasını yapar.
    pub fn new(
        token: impl Into<String>,
        intents: u64,
        presence_status: impl Into<String>,
        custom_status: Option<impl Into<String>>,
    ) -> Result<Self, MicupError> {
        let token_str = token.into();
        Bot::validate_token(&token_str)?;
        let client = Arc::new(Client::new(&token_str)?);
        let shard = Shard::new(&token_str, intents).with_presence(presence_status, custom_status);
        let voice_manager = Arc::new(VoiceManager::new().with_shard_sender(shard.sender()));
        let context = Context::new(Arc::clone(&client))
            .with_shard_sender(shard.sender())
            .with_voice_manager(voice_manager);
        Ok(Self { shard, context })
    }

    pub(crate) fn from_shard_and_context(shard: Shard, context: Context) -> Self {
        Self { shard, context }
    }

    /// Bağlantının `Context` referansını döndürür.
    pub fn context(&self) -> &Context {
        &self.context
    }

    /// Alt seviye `Shard` nesnesine erişim sağlar.
    pub fn shard(&self) -> &Shard {
        &self.shard
    }

    /// Bot nesnesi ile Tokio görev döngüsünü hatasız koşturur.
    pub async fn run(self, bot: Arc<Bot>) -> Result<(), MicupError> {
        let ctx = self.context.clone();
        self.shard
            .run_typed(move |event| {
                let ctx = ctx.clone();
                let state = Arc::clone(&bot);
                async move {
                    Bot::dispatch_event(state, ctx, event).await;
                }
            })
            .await
    }

    /// Ham/tür güvenli olay dinleyicisi ile olay döngüsünü koşturur.
    pub async fn run_loop<F, Fut>(&self, on_event: F) -> Result<(), MicupError>
    where
        F: FnMut(Event) -> Fut,
        Fut: Future<Output = ()>,
    {
        self.shard.run_typed(on_event).await
    }
}

/// Hem closure tabanlı hızlı kurulumu hem de Trait tabanlı mimariyi destekleyen Bot motoru.
pub struct Bot {
    token: String,
    intents: u64,
    presence_status: String,
    custom_status: Option<String>,
    gateway_url: Option<String>,
    api_base_url: Option<String>,
    identify_flags: Option<u64>,
    intent_fallback: bool,
    ready_handler: Option<ReadyHandler>,
    message_handler: Option<MessageHandler>,
    interaction_handler: Option<InteractionHandler>,
    command_handlers: HashMap<String, InteractionHandler>,
    autocomplete_handlers: HashMap<String, InteractionHandler>,
    button_handlers: HashMap<String, InteractionHandler>,
    button_prefix_handlers: Vec<(String, InteractionHandler)>,
    select_menu_handlers: HashMap<String, InteractionHandler>,
    modal_handlers: HashMap<String, InteractionHandler>,
    voice_state_handler: Option<VoiceStateHandler>,
    voice_server_handler: Option<VoiceServerHandler>,
    event_handler: Option<EventHandlerFn>,
    trait_handler: Option<Arc<dyn EventHandler>>,
}

impl Bot {
    /// Token ile yeni bir Bot oluşturur (varsayılan niyetler: GUILDS | GUILD_MESSAGES | MESSAGE_CONTENT).
    pub fn from_token(token: impl Into<String>) -> Self {
        Self {
            token: token.into(),
            intents: Intents::default_intents().bits(),
            presence_status: "online".to_string(),
            custom_status: None,
            gateway_url: None,
            api_base_url: None,
            identify_flags: None,
            intent_fallback: false,
            ready_handler: None,
            message_handler: None,
            interaction_handler: None,
            command_handlers: HashMap::new(),
            autocomplete_handlers: HashMap::new(),
            button_handlers: HashMap::new(),
            button_prefix_handlers: Vec::new(),
            select_menu_handlers: HashMap::new(),
            modal_handlers: HashMap::new(),
            voice_state_handler: None,
            voice_server_handler: None,
            event_handler: None,
            trait_handler: None,
        }
    }

    /// Yapıcı (builder) deseni ile token vererek yeni bir Bot başlatır.
    pub fn builder(token: impl Into<String>) -> Self {
        Self::from_token(token)
    }

    /// Token ile yeni bir Bot oluşturur (`from_token` eşanlamlısı).
    pub fn new(token: impl Into<String>) -> Self {
        Self::from_token(token)
    }

    /// Tokeni hemen doğrulayarak yeni bir Bot oluşturur.
    pub fn try_from_token(token: impl Into<String>) -> Result<Self, MicupError> {
        let token_str = token.into();
        Self::validate_token(&token_str)?;
        Ok(Self::from_token(token_str))
    }

    /// Bot token formatını doğrular (boşluk, kontrol karakterleri ve HTTP başlık geçerliliği).
    pub fn validate_token(token: &str) -> Result<(), MicupError> {
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err(MicupError::InvalidToken(
                "Bot tokeni boş olamaz".to_string(),
            ));
        }
        if trimmed.chars().any(|c| c.is_ascii_control()) {
            return Err(MicupError::InvalidToken(
                "Bot tokeni kontrol karakterleri içeremez".to_string(),
            ));
        }
        if reqwest::header::HeaderValue::from_str(&format!("Bot {trimmed}")).is_err() {
            return Err(MicupError::InvalidToken(
                "Bot tokeni HTTP başlığı için geçersiz karakterler içeriyor".to_string(),
            ));
        }
        Ok(())
    }

    /// Bot yapılandırmasını ve tokenini doğrular.
    pub fn validate(&self) -> Result<(), MicupError> {
        Self::validate_token(&self.token)
    }

    /// Yapılandırılmış bot tokenini döndürür.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Yapılandırılmış niyet (intents) bit maskesini döndürür.
    pub fn intents_bits(&self) -> u64 {
        self.intents
    }

    /// Ağ geçidi niyetlerini ayarlar.
    pub fn intents(mut self, intents: Intents) -> Self {
        self.intents = intents.bits();
        self
    }

    /// Ham sayısal niyet bit maskesini ayarlar.
    pub fn intents_raw(mut self, bits: u64) -> Self {
        self.intents = bits;
        self
    }

    /// Gateway `4014` (Disallowed Intents) hatasında ayrıcalıklı intent'leri kaldırarak otomatik yeniden bağlanmayı açar.
    pub fn with_intent_fallback(mut self, enabled: bool) -> Self {
        self.intent_fallback = enabled;
        self
    }

    /// Özel Gateway WebSocket URL'si belirler.
    pub fn with_gateway_url(mut self, url: impl Into<String>) -> Self {
        self.gateway_url = Some(url.into());
        self
    }

    /// Özel REST API temel URL'si belirler (ör. `https://micup.gg/api/v9`).
    pub fn with_api_base_url(mut self, url: impl Into<String>) -> Self {
        self.api_base_url = Some(url.into());
        self
    }

    /// Gateway `IDENTIFY` `d.flags` bit maskesini ayarlar (`GatewayIdentifyFlags`).
    pub fn with_identify_flags(mut self, flags: u64) -> Self {
        self.identify_flags = Some(flags);
        self
    }

    /// Bot durumunu ve özel durum metnini ayarlar.
    pub fn with_presence(
        mut self,
        status: impl Into<String>,
        custom_status: impl Into<String>,
    ) -> Self {
        self.presence_status = status.into();
        self.custom_status = Some(custom_status.into());
        self
    }

    /// Botun çevrimiçi durumunu (online, idle, dnd, invisible) ayarlar.
    pub fn status(mut self, status: impl Into<String>) -> Self {
        self.presence_status = status.into();
        self
    }

    /// Botun özel durum (custom activity) metnini ayarlar.
    pub fn custom_status(mut self, custom: impl Into<String>) -> Self {
        self.custom_status = Some(custom.into());
        self
    }

    /// Bot hazır olduğunda çalışacak fonksiyon.
    pub fn on_ready<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(Context, ReadyEvent) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.ready_handler = Some(Box::new(move |ctx, ready| Box::pin(handler(ctx, ready))));
        self
    }

    /// Yeni bir mesaj geldiğinde çalışacak fonksiyon.
    pub fn on_message<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(Context, Message) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.message_handler = Some(Box::new(move |ctx, msg| Box::pin(handler(ctx, msg))));
        self
    }

    /// Belirtilen Slash komutu tetiklendiğinde doğrudan çalışacak yönlendirici fonksiyon.
    pub fn on_command<F, Fut>(mut self, command_name: impl Into<String>, handler: F) -> Self
    where
        F: Fn(Context, Interaction) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.command_handlers.insert(
            command_name.into(),
            Box::new(move |ctx, i| Box::pin(handler(ctx, i))),
        );
        self
    }

    /// Belirtilen Buton (`custom_id`) tıklandığında doğrudan çalışacak yönlendirici fonksiyon.
    pub fn on_button<F, Fut>(mut self, custom_id: impl Into<String>, handler: F) -> Self
    where
        F: Fn(Context, Interaction) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.button_handlers.insert(
            custom_id.into(),
            Box::new(move |ctx, i| Box::pin(handler(ctx, i))),
        );
        self
    }

    /// Belirtilen önek (`custom_id` starts_with) ile başlayan bileşen etkileşimlerini yönlendirir.
    pub fn on_button_prefix<F, Fut>(mut self, prefix: impl Into<String>, handler: F) -> Self
    where
        F: Fn(Context, Interaction) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.button_prefix_handlers.push((
            prefix.into(),
            Box::new(move |ctx, i| Box::pin(handler(ctx, i))),
        ));
        self
    }

    /// Belirtilen Seçim Menüsü (`custom_id`) kullanıldığında çalışacak yönlendirici fonksiyon.
    pub fn on_select_menu<F, Fut>(mut self, custom_id: impl Into<String>, handler: F) -> Self
    where
        F: Fn(Context, Interaction) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.select_menu_handlers.insert(
            custom_id.into(),
            Box::new(move |ctx, i| Box::pin(handler(ctx, i))),
        );
        self
    }

    /// Belirtilen Modal Form (`custom_id`) gönderildiğinde çalışacak yönlendirici fonksiyon.
    pub fn on_modal_submit<F, Fut>(mut self, custom_id: impl Into<String>, handler: F) -> Self
    where
        F: Fn(Context, Interaction) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.modal_handlers.insert(
            custom_id.into(),
            Box::new(move |ctx, i| Box::pin(handler(ctx, i))),
        );
        self
    }

    /// Belirtilen Slash komutu için otomatik tamamlama (`Autocomplete`) istendiğinde çalışır.
    pub fn on_autocomplete<F, Fut>(mut self, command_name: impl Into<String>, handler: F) -> Self
    where
        F: Fn(Context, Interaction) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.autocomplete_handlers.insert(
            command_name.into(),
            Box::new(move |ctx, i| Box::pin(handler(ctx, i))),
        );
        self
    }

    /// Gelen tüm etkileşimler (Interaction) için genel dinleyici.
    pub fn on_interaction<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(Context, Interaction) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.interaction_handler = Some(Box::new(move |ctx, i| Box::pin(handler(ctx, i))));
        self
    }

    /// Ses durumu değişiklikleri (`VOICE_STATE_UPDATE`) için dinleyici.
    pub fn on_voice_state<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(Context, VoiceState) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.voice_state_handler = Some(Box::new(move |ctx, vs| Box::pin(handler(ctx, vs))));
        self
    }

    /// Ses sunucusu güncellemeleri (`VOICE_SERVER_UPDATE` / LiveKit endpoint) için dinleyici.
    pub fn on_voice_server<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(Context, VoiceServerUpdate) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.voice_server_handler = Some(Box::new(move |ctx, vsu| Box::pin(handler(ctx, vsu))));
        self
    }

    /// Ham/tür güvenli tüm olaylar için genel dinleyici.
    pub fn on_event<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(Context, Event) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        self.event_handler = Some(Box::new(move |ctx, ev| Box::pin(handler(ctx, ev))));
        self
    }

    /// Yapısal `EventHandler` trait uygulayıcısını bağlar.
    pub fn handler<H: EventHandler>(mut self, handler: H) -> Self {
        self.trait_handler = Some(Arc::new(handler));
        self
    }

    /// Olayları dahili ses yöneticisine, trait ve closure dinleyicilerine yönlendirir.
    async fn dispatch_event(state: Arc<Self>, ctx: Context, event: Event) {
        // 0. Dahili VoiceManager olay senkronizasyonu
        match &event {
            Event::Ready(ready) => ctx.notify_voice_ready(ready),
            Event::VoiceStateUpdate(vs) => ctx.notify_voice_state(vs),
            Event::VoiceServerUpdate(vsu) => ctx.notify_voice_server(vsu),
            Event::GatewayError(ge) => ctx.notify_voice_gateway_error(ge),
            _ => {}
        }

        // 1. Genel trait handler
        if let Some(ref th) = state.trait_handler {
            th.on_event(ctx.clone(), event.clone()).await;
        }
        // 2. Genel closure handler
        if let Some(ref eh) = state.event_handler {
            eh(ctx.clone(), event.clone()).await;
        }

        match event {
            Event::Ready(ready) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_ready(ctx.clone(), ready.clone()).await;
                }
                if let Some(ref rh) = state.ready_handler {
                    rh(ctx, ready).await;
                }
            }
            Event::Resumed => {
                if let Some(ref th) = state.trait_handler {
                    th.on_resumed(ctx).await;
                }
            }
            Event::MessageCreate(msg) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_message(ctx.clone(), msg.clone()).await;
                }
                if let Some(ref mh) = state.message_handler {
                    mh(ctx, msg).await;
                }
            }
            Event::MessageUpdate(msg) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_message_update(ctx, msg).await;
                }
            }
            Event::MessageDelete(del) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_message_delete(ctx, del).await;
                }
            }
            Event::MessageDeleteBulk(bulk) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_message_delete_bulk(ctx, bulk).await;
                }
            }
            Event::MessageReactionAdd(add) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_reaction_add(ctx, add).await;
                }
            }
            Event::MessageReactionRemove(rem) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_reaction_remove(ctx, rem).await;
                }
            }
            Event::InteractionCreate(interaction) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_interaction(ctx.clone(), interaction.clone()).await;
                }

                // Slash komut yönlendirmesi
                if interaction.kind == InteractionType::ApplicationCommand {
                    if let Some(name) = interaction.command_name() {
                        if let Some(cmd_fn) = state.command_handlers.get(name) {
                            cmd_fn(ctx, interaction).await;
                            return;
                        }
                    }
                }

                // Autocomplete yönlendirmesi
                if interaction.kind == InteractionType::ApplicationCommandAutocomplete {
                    if let Some(name) = interaction.command_name() {
                        if let Some(ac_fn) = state.autocomplete_handlers.get(name) {
                            ac_fn(ctx, interaction).await;
                            return;
                        }
                    }
                }

                // Modal gönderimi yönlendirmesi
                if interaction.kind == InteractionType::ModalSubmit {
                    if let Some(cid) = interaction.custom_id() {
                        if let Some(modal_fn) = state.modal_handlers.get(cid) {
                            modal_fn(ctx, interaction).await;
                            return;
                        }
                    }
                }

                // Mesaj bileşeni (Buton / Seçim Menüsü) yönlendirmesi
                if interaction.kind == InteractionType::MessageComponent {
                    if let Some(cid) = interaction.custom_id() {
                        let is_select = interaction
                            .data
                            .as_ref()
                            .and_then(|d| d.component_type)
                            .is_some_and(|t| matches!(t, 3 | 5 | 6 | 7 | 8));
                        if is_select {
                            if let Some(sel_fn) = state.select_menu_handlers.get(cid) {
                                sel_fn(ctx, interaction).await;
                                return;
                            }
                        }
                        if let Some(btn_fn) = state.button_handlers.get(cid) {
                            btn_fn(ctx, interaction).await;
                            return;
                        }
                        for (prefix, handler) in &state.button_prefix_handlers {
                            if cid.starts_with(prefix) {
                                handler(ctx, interaction).await;
                                return;
                            }
                        }
                    }
                }

                if let Some(ref ih) = state.interaction_handler {
                    ih(ctx, interaction).await;
                }
            }
            Event::GuildCreate(guild) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_create(ctx, guild).await;
                }
            }
            Event::GuildUpdate(guild) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_update(ctx, guild).await;
                }
            }
            Event::GuildDelete(guild_id) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_delete(ctx, guild_id).await;
                }
            }
            Event::GuildMemberAdd(member) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_member_add(ctx, member).await;
                }
            }
            Event::GuildMemberUpdate(member) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_member_update(ctx, member).await;
                }
            }
            Event::GuildMemberRemove(rem) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_member_remove(ctx, rem).await;
                }
            }
            Event::GuildMembersChunk(chunk) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_members_chunk(ctx, chunk).await;
                }
            }
            Event::GuildRoleCreate(role) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_role_create(ctx, role).await;
                }
            }
            Event::GuildRoleUpdate(role) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_role_update(ctx, role).await;
                }
            }
            Event::GuildRoleDelete { guild_id, role_id } => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_role_delete(ctx, guild_id, role_id).await;
                }
            }
            Event::GuildBanAdd(ban) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_ban_add(ctx, ban).await;
                }
            }
            Event::GuildBanRemove(ban) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_ban_remove(ctx, ban).await;
                }
            }
            Event::GuildAuditLogEntryCreate(entry) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_audit_log_entry_create(ctx, entry).await;
                }
            }
            Event::InviteCreate(inv) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_invite_create(ctx, inv).await;
                }
            }
            Event::InviteDelete(inv) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_invite_delete(ctx, inv).await;
                }
            }
            Event::GuildEmojisUpdate(upd) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_emojis_update(ctx, upd).await;
                }
            }
            Event::GuildStickersUpdate(upd) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_guild_stickers_update(ctx, upd).await;
                }
            }
            Event::WebhooksUpdate(upd) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_webhooks_update(ctx, upd).await;
                }
            }
            Event::ChannelCreate(ch) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_channel_create(ctx, ch).await;
                }
            }
            Event::ChannelUpdate(ch) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_channel_update(ctx, ch).await;
                }
            }
            Event::ChannelDelete(ch) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_channel_delete(ctx, ch).await;
                }
            }
            Event::ThreadCreate(ch) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_thread_create(ctx, ch).await;
                }
            }
            Event::ThreadUpdate(ch) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_thread_update(ctx, ch).await;
                }
            }
            Event::ThreadDelete(ch) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_thread_delete(ctx, ch).await;
                }
            }
            Event::VoiceStateUpdate(voice) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_voice_state(ctx.clone(), voice.clone()).await;
                }
                if let Some(ref vh) = state.voice_state_handler {
                    vh(ctx, voice).await;
                }
            }
            Event::VoiceServerUpdate(vsu) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_voice_server(ctx.clone(), vsu.clone()).await;
                }
                if let Some(ref vsh) = state.voice_server_handler {
                    vsh(ctx, vsu).await;
                }
            }
            Event::VoiceRoomStageUpdate(stage_upd) => {
                if let Some(ref th) = state.trait_handler {
                    if let Some(ref stage) = stage_upd.stage {
                        th.on_stage_update(ctx.clone(), stage.clone()).await;
                    }
                    th.on_voice_room_stage(ctx, stage_upd).await;
                }
            }
            Event::VoiceRoomSeatUpdate(seat_upd) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_voice_room_seat_update(ctx, seat_upd).await;
                }
            }
            Event::GatewayError(err) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_gateway_error(ctx, err).await;
                }
            }
            Event::UserUpdate(user) => {
                if let Some(ref th) = state.trait_handler {
                    th.on_user_update(ctx, user).await;
                }
            }
            Event::Unknown { .. } => {}
        }
    }

    fn build_runner(bot: &Self, intents: u64) -> Result<GatewayRunner, MicupError> {
        let mut client = Client::new(&bot.token)?;
        if let Some(ref api_base) = bot.api_base_url {
            client = client.with_base_url(api_base);
        }
        let client = Arc::new(client);

        let mut shard = Shard::new(&bot.token, intents)
            .with_presence(&bot.presence_status, bot.custom_status.as_deref());
        if let Some(ref gw) = bot.gateway_url {
            shard = shard.with_gateway_url(gw);
        }
        if let Some(flags) = bot.identify_flags {
            shard = shard.with_identify_flags(flags);
        }

        let voice_manager = Arc::new(VoiceManager::new().with_shard_sender(shard.sender()));
        let context = Context::new(Arc::clone(&client))
            .with_shard_sender(shard.sender())
            .with_voice_manager(voice_manager);
        Ok(GatewayRunner::from_shard_and_context(shard, context))
    }

    /// Botu başlatır, REST Client ve Gateway bağlantısını kurup GatewayRunner ile Tokio görev döngüsünü yürütür.
    pub async fn run(self) -> Result<(), MicupError> {
        self.validate()?;
        let initial_intents = self.intents;
        let fallback_enabled = self.intent_fallback;
        let bot = Arc::new(self);

        let runner = Self::build_runner(&bot, initial_intents)?;
        match runner.run(Arc::clone(&bot)).await {
            Err(MicupError::Gateway(msg))
                if fallback_enabled
                    && msg.contains("4014")
                    && Intents::new(initial_intents).has_privileged() =>
            {
                let safe_intents = Intents::new(initial_intents).without_privileged().bits();
                tracing::warn!(
                    initial_intents,
                    fallback_intents = safe_intents,
                    "Gateway 4014 (Disallowed Intents): ayrıcalıklı intent'ler kaldırılarak yeniden bağlanılıyor"
                );
                let retry_runner = Self::build_runner(&bot, safe_intents)?;
                retry_runner.run(bot).await
            }
            other => other,
        }
    }

    /// `run` metodunun asenkron eşanlamlısı (alias). Tokio tabanlı Gateway görev döngüsünü koşturur.
    pub async fn start(self) -> Result<(), MicupError> {
        self.run().await
    }

    /// Botu arka planda bir Tokio görevi (task) olarak başlatır ve görev tanıtıcısını (`JoinHandle`) döndürür.
    pub fn spawn(self) -> tokio::task::JoinHandle<Result<(), MicupError>> {
        tokio::spawn(async move { self.run().await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::Id;

    #[test]
    fn test_bot_from_token_and_builder() {
        let bot = Bot::from_token("valid_bot_token")
            .intents(Intents::new(Intents::GUILDS | Intents::GUILD_MESSAGES))
            .with_presence("idle", "kod yazıyor");

        assert_eq!(bot.token(), "valid_bot_token");
        assert_eq!(bot.presence_status, "idle");
        assert_eq!(bot.custom_status.as_deref(), Some("kod yazıyor"));
        assert_eq!(
            bot.intents_bits(),
            Intents::new(Intents::GUILDS | Intents::GUILD_MESSAGES).bits()
        );

        let bot2 = Bot::builder("another_token")
            .status("dnd")
            .custom_status("rahatsız etmeyin");
        assert_eq!(bot2.token(), "another_token");
        assert_eq!(bot2.presence_status, "dnd");
        assert_eq!(bot2.custom_status.as_deref(), Some("rahatsız etmeyin"));
    }

    #[test]
    fn test_token_validation() {
        assert!(Bot::validate_token("valid_token_123").is_ok());
        assert!(Bot::validate_token("").is_err());
        assert!(Bot::validate_token("   ").is_err());
        assert!(Bot::validate_token("token\nwith\nnewline").is_err());
        assert!(Bot::validate_token("token\x00with_null").is_err());

        assert!(Bot::try_from_token("valid_token").is_ok());
        assert!(Bot::try_from_token("").is_err());
    }

    #[test]
    fn test_gateway_runner_construction() {
        let runner = GatewayRunner::new(
            "valid_token",
            Intents::default_intents().bits(),
            "online",
            Some("micup-rs"),
        );
        assert!(runner.is_ok());

        let invalid_runner = GatewayRunner::new(
            "",
            Intents::default_intents().bits(),
            "online",
            None::<&str>,
        );
        assert!(invalid_runner.is_err());
    }

    #[test]
    fn test_handler_registration_and_builder_methods() {
        let bot = Bot::from_token("token")
            .on_ready(|_, _| async move {})
            .on_message(|_, _| async move {})
            .on_command("ping", |_, _| async move {})
            .on_button("btn_1", |_, _| async move {})
            .on_interaction(|_, _| async move {})
            .on_voice_state(|_, _| async move {})
            .on_voice_server(|_, _| async move {})
            .on_event(|_, _| async move {});

        assert!(bot.ready_handler.is_some());
        assert!(bot.message_handler.is_some());
        assert!(bot.command_handlers.contains_key("ping"));
        assert!(bot.button_handlers.contains_key("btn_1"));
        assert!(bot.interaction_handler.is_some());
        assert!(bot.voice_state_handler.is_some());
        assert!(bot.voice_server_handler.is_some());
        assert!(bot.event_handler.is_some());
    }

    #[tokio::test]
    async fn test_extended_handlers_and_trait_dispatch() {
        use crate::events::GatewayErrorEvent;
        use crate::interaction::{Interaction, InteractionData, InteractionType};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        struct SpyHandler {
            role_deleted: Arc<AtomicBool>,
            gw_errors: Arc<AtomicUsize>,
        }

        impl EventHandler for SpyHandler {
            fn on_guild_role_delete(
                &self,
                _ctx: Context,
                guild_id: Id,
                role_id: Id,
            ) -> crate::events::BoxFuture<'_, ()> {
                let flag = Arc::clone(&self.role_deleted);
                Box::pin(async move {
                    if guild_id.get() == 10 && role_id.get() == 20 {
                        flag.store(true, Ordering::SeqCst);
                    }
                })
            }

            fn on_gateway_error(
                &self,
                _ctx: Context,
                _err: GatewayErrorEvent,
            ) -> crate::events::BoxFuture<'_, ()> {
                let count = Arc::clone(&self.gw_errors);
                Box::pin(async move {
                    count.fetch_add(1, Ordering::SeqCst);
                })
            }
        }

        let role_deleted = Arc::new(AtomicBool::new(false));
        let gw_errors = Arc::new(AtomicUsize::new(0));
        let btn_prefix_hit = Arc::new(AtomicBool::new(false));
        let select_hit = Arc::new(AtomicBool::new(false));
        let modal_hit = Arc::new(AtomicBool::new(false));
        let auto_hit = Arc::new(AtomicBool::new(false));

        let btn_flag = Arc::clone(&btn_prefix_hit);
        let sel_flag = Arc::clone(&select_hit);
        let mod_flag = Arc::clone(&modal_hit);
        let auto_flag = Arc::clone(&auto_hit);

        let bot = Arc::new(
            Bot::from_token("token")
                .with_intent_fallback(false)
                .with_gateway_url("wss://gw.micup.gg")
                .with_api_base_url("https://api.micup.gg")
                .with_identify_flags(crate::intents::GatewayIdentifyFlags::voice_defaults().bits())
                .handler(SpyHandler {
                    role_deleted: Arc::clone(&role_deleted),
                    gw_errors: Arc::clone(&gw_errors),
                })
                .on_button_prefix("ban:", move |_, _| {
                    let f = Arc::clone(&btn_flag);
                    async move {
                        f.store(true, Ordering::SeqCst);
                    }
                })
                .on_select_menu("role_select", move |_, _| {
                    let f = Arc::clone(&sel_flag);
                    async move {
                        f.store(true, Ordering::SeqCst);
                    }
                })
                .on_modal_submit("reason_modal", move |_, _| {
                    let f = Arc::clone(&mod_flag);
                    async move {
                        f.store(true, Ordering::SeqCst);
                    }
                })
                .on_autocomplete("ara", move |_, _| {
                    let f = Arc::clone(&auto_flag);
                    async move {
                        f.store(true, Ordering::SeqCst);
                    }
                }),
        );

        let client = Arc::new(Client::new("token").unwrap());
        let voice_mgr = Arc::new(crate::voice::VoiceManager::new());
        let ctx = Context::new(client).with_voice_manager(Arc::clone(&voice_mgr));

        Bot::dispatch_event(
            Arc::clone(&bot),
            ctx.clone(),
            Event::GuildRoleDelete {
                guild_id: Id(10),
                role_id: Id(20),
            },
        )
        .await;
        assert!(role_deleted.load(Ordering::SeqCst));

        // Ready olayı bot kullanıcı kimliğini VoiceManager'a kaydetmeli
        Bot::dispatch_event(
            Arc::clone(&bot),
            ctx.clone(),
            Event::Ready(crate::events::ReadyEvent {
                v: 10,
                user: crate::models::User {
                    id: Id(700),
                    username: "micup_bot".to_string(),
                    ..Default::default()
                },
                session_id: "sess_1".to_string(),
                resume_gateway_url: None,
                guilds: vec![],
            }),
        )
        .await;

        // VoiceStateUpdate içsel VoiceManager'a aktarılmalı
        Bot::dispatch_event(
            Arc::clone(&bot),
            ctx.clone(),
            Event::VoiceStateUpdate(crate::events::VoiceState {
                guild_id: Some(Id(500)),
                channel_id: Some(Id(600)),
                user_id: Id(700),
                connection_id: Some("conn_bot".to_string()),
                ..Default::default()
            }),
        )
        .await;
        assert_eq!(
            voice_mgr.known_connection_id(500, 600).as_deref(),
            Some("conn_bot")
        );

        Bot::dispatch_event(
            Arc::clone(&bot),
            ctx.clone(),
            Event::GatewayError(GatewayErrorEvent {
                code: "VOICE_FAILED".to_string(),
                message: "bağlantı reddedildi".to_string(),
                guild_id: Some(Id(500)),
                channel_id: Some(Id(600)),
                connection_id: None,
            }),
        )
        .await;
        assert_eq!(gw_errors.load(Ordering::SeqCst), 1);

        // Button prefix
        Bot::dispatch_event(
            Arc::clone(&bot),
            ctx.clone(),
            Event::InteractionCreate(Interaction {
                kind: InteractionType::MessageComponent,
                data: Some(Box::new(InteractionData {
                    custom_id: Some("ban:12345".to_string()),
                    component_type: Some(2),
                    ..Default::default()
                })),
                ..Default::default()
            }),
        )
        .await;
        assert!(btn_prefix_hit.load(Ordering::SeqCst));

        // Select menu (component_type = 3)
        Bot::dispatch_event(
            Arc::clone(&bot),
            ctx.clone(),
            Event::InteractionCreate(Interaction {
                kind: InteractionType::MessageComponent,
                data: Some(Box::new(InteractionData {
                    custom_id: Some("role_select".to_string()),
                    component_type: Some(3),
                    values: vec!["99".to_string()],
                    ..Default::default()
                })),
                ..Default::default()
            }),
        )
        .await;
        assert!(select_hit.load(Ordering::SeqCst));

        // Modal submit
        Bot::dispatch_event(
            Arc::clone(&bot),
            ctx.clone(),
            Event::InteractionCreate(Interaction {
                kind: InteractionType::ModalSubmit,
                data: Some(Box::new(InteractionData {
                    custom_id: Some("reason_modal".to_string()),
                    ..Default::default()
                })),
                ..Default::default()
            }),
        )
        .await;
        assert!(modal_hit.load(Ordering::SeqCst));

        // Autocomplete
        Bot::dispatch_event(
            Arc::clone(&bot),
            ctx,
            Event::InteractionCreate(Interaction {
                kind: InteractionType::ApplicationCommandAutocomplete,
                data: Some(Box::new(InteractionData {
                    name: Some("ara".to_string()),
                    ..Default::default()
                })),
                ..Default::default()
            }),
        )
        .await;
        assert!(auto_hit.load(Ordering::SeqCst));
    }
}
