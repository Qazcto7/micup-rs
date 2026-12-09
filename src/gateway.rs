//! Micup Gateway (WebSocket) bağlantı yöneticisi ve olay döngüsü.
//!
//! Micup / Fluxer WebSocket ağ geçidine bağlanır, Hello/Identify/Resume akışını yönetir,
//! zombi bağlantı kontrolüyle (Heartbeat ACK) kalp atışlarını sürdürür, ses ve kamera durumlarını
//! (Opcode 4 VoiceStateUpdate) yönetir ve gelen olayları dinleyiciye aktarır.

use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, Mutex};
use tokio_tungstenite::connect_async_with_config;
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, error, info, warn};

use crate::error::MicupError;
use crate::models::constants::GATEWAY_URL;
use crate::models::Id;

#[derive(Serialize, Deserialize, Debug)]
pub struct GatewayPayload {
    pub op: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub d: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct GatewayPresence {
    pub status: String,
    pub custom_status: Option<String>,
}

impl Default for GatewayPresence {
    fn default() -> Self {
        Self {
            status: "online".to_string(),
            custom_status: None,
        }
    }
}

/// Ses ve kamera durumu güncellemesi (`Opcode 4`).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GatewayVoiceState {
    pub guild_id: Id,
    pub channel_id: Option<Id>,
    pub self_mute: bool,
    pub self_deaf: bool,
    pub self_video: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    #[serde(default)]
    pub self_stream: bool,
}

impl GatewayVoiceState {
    pub fn join(
        guild_id: u64,
        channel_id: u64,
        self_mute: bool,
        self_deaf: bool,
        self_video: bool,
    ) -> Self {
        Self {
            guild_id: Id(guild_id),
            channel_id: Some(Id(channel_id)),
            self_mute,
            self_deaf,
            self_video,
            connection_id: None,
            self_stream: false,
        }
    }

    pub fn leave(guild_id: u64) -> Self {
        Self {
            guild_id: Id(guild_id),
            channel_id: None,
            self_mute: false,
            self_deaf: false,
            self_video: false,
            connection_id: None,
            self_stream: false,
        }
    }

    pub fn with_connection_id(mut self, connection_id: impl Into<String>) -> Self {
        self.connection_id = Some(connection_id.into());
        self
    }

    pub fn with_stream(mut self, self_stream: bool) -> Self {
        self.self_stream = self_stream;
        self
    }
}

/// Çalışma zamanında Gateway'e gönderilebilecek komutlar.
#[derive(Clone, Debug)]
pub enum ShardCommand {
    VoiceState(GatewayVoiceState),
    PresenceUpdate {
        status: String,
        activities: Vec<Value>,
        since: Option<u64>,
        afk: bool,
    },
    RequestGuildMembers {
        guild_id: Id,
        query: Option<String>,
        limit: Option<u32>,
        presences: bool,
        user_ids: Vec<Id>,
        nonce: Option<String>,
    },
    Shutdown,
}

/// Çalışan ağ geçidi bağlantısına dışarıdan komut (ses kanalına katılma, kamera açma, durum, üye sorgulama vb.) gönderme kolu.
#[derive(Clone)]
pub struct ShardSender {
    tx: mpsc::UnboundedSender<ShardCommand>,
    latency_ms: Arc<AtomicI64>,
}

impl ShardSender {
    /// Son ölçülen WebSocket Gateway Heartbeat gecikmesini (ms) döndürür.
    /// İlk Heartbeat ACK henüz alınmadıysa `None` döner.
    pub fn latency_ms(&self) -> Option<u64> {
        let v = self.latency_ms.load(Ordering::Relaxed);
        if v >= 0 {
            Some(v as u64)
        } else {
            None
        }
    }
    /// Doğrudan bir `GatewayVoiceState` (`Opcode 4`) gönderir.
    pub fn send_voice_state(&self, voice_state: GatewayVoiceState) -> Result<(), MicupError> {
        self.tx
            .send(ShardCommand::VoiceState(voice_state))
            .map_err(|e| MicupError::Other(e.to_string()))
    }

    /// Bir ses kanalına katılır (`connection_id` göndermeden; Micup'ta yeni oturum açar).
    ///
    /// `self_video: true` verilirse Micup'ta botun kamerası açılır.
    pub fn join_voice_channel(
        &self,
        guild_id: u64,
        channel_id: u64,
        self_mute: bool,
        self_deaf: bool,
        self_video: bool,
    ) -> Result<(), MicupError> {
        self.send_voice_state(GatewayVoiceState::join(
            guild_id, channel_id, self_mute, self_deaf, self_video,
        ))
    }

    /// Mevcut veya belirli `connection_id` ile ses durumunu günceller (`Opcode 4`).
    #[allow(clippy::too_many_arguments)]
    pub fn join_voice_with_connection(
        &self,
        guild_id: u64,
        channel_id: u64,
        connection_id: Option<&str>,
        self_mute: bool,
        self_deaf: bool,
        self_video: bool,
        self_stream: bool,
    ) -> Result<(), MicupError> {
        let mut state =
            GatewayVoiceState::join(guild_id, channel_id, self_mute, self_deaf, self_video)
                .with_stream(self_stream);
        if let Some(cid) = connection_id {
            state = state.with_connection_id(cid);
        }
        self.send_voice_state(state)
    }

    /// Ses kanalında kamera durumunu günceller.
    pub fn set_camera(
        &self,
        guild_id: u64,
        channel_id: u64,
        enabled: bool,
    ) -> Result<(), MicupError> {
        self.join_voice_channel(guild_id, channel_id, false, false, enabled)
    }

    /// Ses kanalından ayrılır (`Opcode 4`, `channel_id: null`).
    pub fn leave_voice_channel(&self, guild_id: u64) -> Result<(), MicupError> {
        self.send_voice_state(GatewayVoiceState::leave(guild_id))
    }

    /// Belirli bir ses oturumunu (`connection_id`) kapatır.
    pub fn leave_voice_connection(
        &self,
        guild_id: u64,
        connection_id: Option<&str>,
    ) -> Result<(), MicupError> {
        let mut state = GatewayVoiceState::leave(guild_id);
        if let Some(cid) = connection_id {
            state = state.with_connection_id(cid);
        }
        self.send_voice_state(state)
    }

    /// Botun durumunu ve aktivitelerini çalışma zamanında günceller (`Opcode 3`).
    pub fn set_presence(
        &self,
        status: impl Into<String>,
        activities: Vec<Value>,
        afk: bool,
    ) -> Result<(), MicupError> {
        self.tx
            .send(ShardCommand::PresenceUpdate {
                status: status.into(),
                activities,
                since: None,
                afk,
            })
            .map_err(|e| MicupError::Other(e.to_string()))
    }

    /// Özel durum metni ile durumu hızlıca günceller (`Opcode 3`, `type: 4`).
    pub fn set_custom_presence(
        &self,
        status: impl Into<String>,
        custom_status: Option<&str>,
    ) -> Result<(), MicupError> {
        let activities = match custom_status {
            Some(text) if !text.is_empty() => vec![serde_json::json!({
                "name": "Custom Status",
                "type": 4,
                "state": text
            })],
            _ => Vec::new(),
        };
        self.set_presence(status, activities, false)
    }

    /// Sunucu üyelerini parça parça talep eder (`Opcode 8: REQUEST_GUILD_MEMBERS`).
    pub fn request_guild_members(
        &self,
        guild_id: u64,
        query: Option<&str>,
        limit: Option<u32>,
        presences: bool,
        user_ids: Vec<u64>,
        nonce: Option<String>,
    ) -> Result<(), MicupError> {
        self.tx
            .send(ShardCommand::RequestGuildMembers {
                guild_id: Id(guild_id),
                query: query.map(str::to_string),
                limit,
                presences,
                user_ids: user_ids.into_iter().map(Id).collect(),
                nonce,
            })
            .map_err(|e| MicupError::Other(e.to_string()))
    }

    /// Shard bağlantısını temiz şekilde sonlandırır.
    pub fn shutdown(&self) -> Result<(), MicupError> {
        self.tx
            .send(ShardCommand::Shutdown)
            .map_err(|e| MicupError::Other(e.to_string()))
    }
}

/// WebSocket uç noktasına `?v=10&encoding=json` sorgu parametrelerini güvenli biçimde ekler.
pub fn normalize_gateway_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.contains('?') {
        if trimmed.contains("encoding=") {
            trimmed.to_string()
        } else {
            format!("{trimmed}&v=10&encoding=json")
        }
    } else {
        format!("{trimmed}/?v=10&encoding=json")
    }
}

pub struct Shard {
    token: String,
    intents: u64,
    presence: GatewayPresence,
    gateway_url: Option<String>,
    identify_flags: Option<u64>,
    shard_info: Option<(u32, u32)>,
    cmd_tx: mpsc::UnboundedSender<ShardCommand>,
    cmd_rx: Arc<Mutex<mpsc::UnboundedReceiver<ShardCommand>>>,
    latency_ms: Arc<AtomicI64>,
}

impl Shard {
    pub fn new(token: impl Into<String>, intents: u64) -> Self {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        Self {
            token: token.into(),
            intents,
            presence: GatewayPresence {
                status: "online".to_string(),
                custom_status: None,
            },
            gateway_url: None,
            identify_flags: None,
            shard_info: None,
            cmd_tx,
            cmd_rx: Arc::new(Mutex::new(cmd_rx)),
            latency_ms: Arc::new(AtomicI64::new(-1)),
        }
    }

    /// Çalışan ağ geçidi oturumuna komut gönderebilmek için bir `ShardSender` üretir.
    pub fn sender(&self) -> ShardSender {
        ShardSender {
            tx: self.cmd_tx.clone(),
            latency_ms: Arc::clone(&self.latency_ms),
        }
    }

    /// Son ölçülen WebSocket Gateway Heartbeat gecikmesini (ms) döndürür.
    pub fn latency_ms(&self) -> Option<u64> {
        let v = self.latency_ms.load(Ordering::Relaxed);
        if v >= 0 {
            Some(v as u64)
        } else {
            None
        }
    }

    /// Özel Gateway WebSocket URL'si (`GET /gateway/bot` çıktısı gibi) belirler.
    pub fn with_gateway_url(mut self, url: impl Into<String>) -> Self {
        self.gateway_url = Some(url.into());
        self
    }

    /// Micup `IDENTIFY` paketi `d.flags` bit maskesini ayarlar (`GatewayIdentifyFlags`).
    pub fn with_identify_flags(mut self, flags: u64) -> Self {
        self.identify_flags = Some(flags);
        self
    }

    /// Sharding bilgisini (`[shard_id, num_shards]`) ayarlar.
    pub fn with_shard_info(mut self, shard_id: u32, num_shards: u32) -> Self {
        self.shard_info = Some((shard_id, num_shards.max(1)));
        self
    }

    /// Botun durumunu (online, idle, dnd) ve özel durum metnini ayarlar.
    pub fn with_presence(
        mut self,
        status: impl Into<String>,
        custom_status: Option<impl Into<String>>,
    ) -> Self {
        self.presence = GatewayPresence {
            status: status.into(),
            custom_status: custom_status.map(Into::into),
        };
        self
    }

    /// Gelen olayları tür güvenli `Event` enum nesnesi olarak dinleyiciye aktarır.
    pub async fn run_typed<F, Fut>(&self, mut on_event: F) -> Result<(), MicupError>
    where
        F: FnMut(crate::events::Event) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        self.run(|name, data| {
            let event = crate::events::Event::parse(&name, data);
            on_event(event)
        })
        .await
    }

    /// Gateway'e bağlanır, Identify/Resume gönderir, kalp atışlarını yönetir,
    /// bağlantı koparsa otomatik olarak Resume ile yeniden bağlanır.
    pub async fn run<F, Fut>(&self, mut on_event: F) -> Result<(), MicupError>
    where
        F: FnMut(String, Value) -> Fut,
        Fut: std::future::Future<Output = ()>,
    {
        let mut session_id: Option<String> = None;
        let mut resume_gateway_url: Option<String> = None;
        let mut last_seq: Option<u64> = None;

        loop {
            let base_url = resume_gateway_url
                .as_deref()
                .or(self.gateway_url.as_deref())
                .unwrap_or(GATEWAY_URL);
            let url = normalize_gateway_url(base_url);
            info!(url = %url, "Micup Gateway bağlantısı kuruluyor...");

            let ws_stream = match connect_async_with_config(&url, None, true).await {
                Ok((stream, _)) => {
                    info!("Micup Gateway TCP & TLS el sıkışması başarılı");
                    stream
                }
                Err(e) => {
                    error!(
                        error = %e,
                        "Gateway bağlantı hatası, 3 saniye sonra yeniden denenecek"
                    );
                    tokio::time::sleep(Duration::from_secs(3)).await;
                    continue;
                }
            };

            let (mut write, mut read) = ws_stream.split();
            let mut heartbeat_interval = Duration::from_millis(41250);
            let mut heartbeat_acked = true;
            let mut hello_received = false;

            // Hello (op: 10) gelene kadar kontrol/ping karelerini atla
            for _ in 0..8 {
                match read.next().await {
                    Some(Ok(Message::Text(text))) => {
                        if let Ok(payload) = serde_json::from_str::<GatewayPayload>(&text) {
                            if payload.op == 10 {
                                if let Some(d) = payload.d {
                                    if let Some(interval) =
                                        d.get("heartbeat_interval").and_then(|v| v.as_u64())
                                    {
                                        heartbeat_interval = Duration::from_millis(interval);
                                        debug!(
                                            interval_ms = interval,
                                            "Hello alındı, kalp atışı süresi ayarlandı"
                                        );
                                    }
                                }
                                hello_received = true;
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(data))) => {
                        let _ = write.send(Message::Pong(data)).await;
                    }
                    Some(Ok(Message::Close(frame))) => {
                        if let Some(err) = close_frame_fatal_error(frame.as_ref()) {
                            return Err(err);
                        }
                        break;
                    }
                    Some(Err(_)) | None => break,
                    _ => {}
                }
            }

            if !hello_received {
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }

            // Resume veya Identify gönder
            if let (Some(sid), Some(seq)) = (session_id.as_deref(), last_seq) {
                info!(session_id = %sid, seq = seq, "Resume paketi gönderiliyor...");
                let resume = serde_json::json!({
                    "op": 6,
                    "d": {
                        "token": self.token,
                        "session_id": sid,
                        "seq": seq
                    }
                });
                if let Err(e) = write.send(Message::Text(resume.to_string())).await {
                    warn!(error = %e, "Resume gönderilemedi, yeniden bağlanılacak");
                    continue;
                }
            } else {
                info!("Identify gönderiliyor...");
                let mut activities = serde_json::json!([]);
                if let Some(custom) = &self.presence.custom_status {
                    activities = serde_json::json!([{
                        "name": "Custom Status",
                        "type": 4,
                        "state": custom
                    }]);
                }

                let mut identify_data = serde_json::json!({
                    "token": self.token,
                    "intents": self.intents,
                    "properties": {
                        "os": std::env::consts::OS,
                        "browser": "micup-rs",
                        "device": "micup-rs"
                    },
                    "presence": {
                        "status": self.presence.status,
                        "since": null,
                        "activities": activities,
                        "afk": false
                    }
                });
                if let Some(obj) = identify_data.as_object_mut() {
                    if let Some(flags) = self.identify_flags {
                        obj.insert("flags".to_string(), serde_json::json!(flags));
                    }
                    if let Some((shard_id, num_shards)) = self.shard_info {
                        obj.insert("shard".to_string(), serde_json::json!([shard_id, num_shards]));
                    }
                }

                let identify = serde_json::json!({
                    "op": 2,
                    "d": identify_data
                });
                if let Err(e) = write.send(Message::Text(identify.to_string())).await {
                    warn!(error = %e, "Identify gönderilemedi, yeniden bağlanılacak");
                    continue;
                }
            }

            let mut ticker = tokio::time::interval(heartbeat_interval);
            ticker.tick().await;

            let mut cmd_rx = self.cmd_rx.lock().await;
            let mut should_shutdown = false;
            let mut fatal_error: Option<MicupError> = None;
            let mut last_heartbeat_sent: Option<Instant> = None;

            loop {
                tokio::select! {
                    _ = ticker.tick() => {
                        if !heartbeat_acked {
                            warn!("Son kalp atışına ACK alınamadı (zombi bağlantı tespit edildi), bağlantı yenileniyor");
                            break;
                        }
                        let heartbeat = serde_json::json!({
                            "op": 1,
                            "d": last_seq
                        });
                        heartbeat_acked = false;
                        last_heartbeat_sent = Some(Instant::now());
                        if let Err(e) = write.send(Message::Text(heartbeat.to_string())).await {
                            warn!(error = %e, "Kalp atışı gönderilemedi");
                            break;
                        }
                    }
                    cmd = cmd_rx.recv() => {
                        if let Some(cmd) = cmd {
                            match cmd {
                                ShardCommand::VoiceState(vs) => {
                                    let mut d = serde_json::json!({
                                        "guild_id": vs.guild_id.to_string(),
                                        "channel_id": vs.channel_id.map(|c| c.to_string()),
                                        "self_mute": vs.self_mute,
                                        "self_deaf": vs.self_deaf,
                                        "self_video": vs.self_video,
                                        "self_stream": vs.self_stream,
                                    });
                                    if let Some(cid) = vs.connection_id {
                                        if let Some(obj) = d.as_object_mut() {
                                            obj.insert("connection_id".to_string(), Value::String(cid));
                                        }
                                    }
                                    let payload = serde_json::json!({
                                        "op": 4,
                                        "d": d
                                    });
                                    if let Err(e) = write.send(Message::Text(payload.to_string())).await {
                                        warn!(error = %e, "Ses durumu (VoiceStateUpdate) gönderilemedi");
                                    } else {
                                        debug!(
                                            guild_id = %vs.guild_id,
                                            channel_id = ?vs.channel_id,
                                            self_video = vs.self_video,
                                            "VoiceStateUpdate (Opcode 4) gönderildi"
                                        );
                                    }
                                }
                                ShardCommand::PresenceUpdate { status, activities, since, afk } => {
                                    let payload = serde_json::json!({
                                        "op": 3,
                                        "d": {
                                            "status": status,
                                            "since": since,
                                            "activities": activities,
                                            "afk": afk,
                                        }
                                    });
                                    if let Err(e) = write.send(Message::Text(payload.to_string())).await {
                                        warn!(error = %e, "Durum güncellemesi (Opcode 3) gönderilemedi");
                                    }
                                }
                                ShardCommand::RequestGuildMembers { guild_id, query, limit, presences, user_ids, nonce } => {
                                    let mut d = serde_json::json!({
                                        "guild_id": guild_id.to_string(),
                                        "presences": presences,
                                    });
                                    if let Some(obj) = d.as_object_mut() {
                                        if let Some(q) = query {
                                            obj.insert("query".to_string(), Value::String(q));
                                        } else if user_ids.is_empty() {
                                            obj.insert("query".to_string(), Value::String(String::new()));
                                        }
                                        if let Some(lim) = limit {
                                            obj.insert("limit".to_string(), serde_json::json!(lim));
                                        } else if user_ids.is_empty() {
                                            obj.insert("limit".to_string(), serde_json::json!(0));
                                        }
                                        if !user_ids.is_empty() {
                                            obj.insert(
                                                "user_ids".to_string(),
                                                serde_json::json!(user_ids.into_iter().map(|id| id.to_string()).collect::<Vec<_>>()),
                                            );
                                        }
                                        if let Some(n) = nonce {
                                            obj.insert("nonce".to_string(), Value::String(n));
                                        }
                                    }
                                    let payload = serde_json::json!({
                                        "op": 8,
                                        "d": d
                                    });
                                    if let Err(e) = write.send(Message::Text(payload.to_string())).await {
                                        warn!(error = %e, "Üye listesi isteği (Opcode 8) gönderilemedi");
                                    }
                                }
                                ShardCommand::Shutdown => {
                                    info!("Shard kapatma komutu alındı, Gateway kapatılıyor");
                                    let _ = write.send(Message::Close(None)).await;
                                    should_shutdown = true;
                                    break;
                                }
                            }
                        }
                    }
                    msg = read.next() => {
                        match msg {
                            Some(Ok(Message::Text(text))) => {
                                if let Ok(p) = serde_json::from_str::<GatewayPayload>(&text) {
                                    if let Some(s) = p.s {
                                        last_seq = Some(s);
                                    }
                                    match p.op {
                                        0 => {
                                            if let (Some(event_name), Some(data)) = (p.t, p.d) {
                                                if event_name == "READY" {
                                                    if let Some(sid) = data.get("session_id").and_then(|v| v.as_str()) {
                                                        session_id = Some(sid.to_string());
                                                        debug!(session_id = %sid, "Oturum kimliği kaydedildi");
                                                    }
                                                    if let Some(url) = data.get("resume_gateway_url").and_then(|v| v.as_str()) {
                                                        resume_gateway_url = Some(url.to_string());
                                                    }
                                                }
                                                on_event(event_name, data).await;
                                            }
                                        }
                                        1 => {
                                            let hb = serde_json::json!({ "op": 1, "d": last_seq });
                                            last_heartbeat_sent = Some(Instant::now());
                                            let _ = write.send(Message::Text(hb.to_string())).await;
                                        }
                                        7 => {
                                            warn!("Opcode 7: Yeniden bağlanma (Reconnect) talep edildi");
                                            break;
                                        }
                                        9 => {
                                            let resumable = p.d.and_then(|v| v.as_bool()).unwrap_or(false);
                                            warn!(resumable = resumable, "Opcode 9: Oturum geçersiz (Invalid Session)");
                                            if !resumable {
                                                session_id = None;
                                                last_seq = None;
                                            }
                                            break;
                                        }
                                        11 => {
                                            heartbeat_acked = true;
                                            if let Some(sent) = last_heartbeat_sent.take() {
                                                let rtt = sent.elapsed().as_millis() as i64;
                                                self.latency_ms.store(rtt, Ordering::Relaxed);
                                                debug!(latency_ms = rtt, "Heartbeat ACK alındı");
                                            } else {
                                                debug!("Heartbeat ACK alındı");
                                            }
                                        }
                                        12 => {
                                            if let Some(data) = p.d {
                                                warn!(payload = ?data, "Opcode 12: GATEWAY_ERROR alındı");
                                                on_event("GATEWAY_ERROR".to_string(), data).await;
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            }
                            Some(Ok(Message::Close(frame))) => {
                                if let Some(err) = close_frame_fatal_error(frame.as_ref()) {
                                    error!(frame = ?frame, "Ölümcül Gateway kapatma kodu, yeniden bağlanma durduruldu");
                                    fatal_error = Some(err);
                                    break;
                                }
                                info!(frame = ?frame, "Gateway bağlantısı kapandı, yeniden bağlanılacak");
                                break;
                            }
                            Some(Err(e)) => {
                                error!(error = %e, "Gateway okuma hatası, yeniden bağlanılacak");
                                break;
                            }
                            None => {
                                warn!("Gateway akışı sonlandı, yeniden bağlanılacak");
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }

            if let Some(err) = fatal_error {
                return Err(err);
            }
            if should_shutdown {
                return Ok(());
            }

            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }
}

fn close_frame_fatal_error(
    frame: Option<&tokio_tungstenite::tungstenite::protocol::CloseFrame<'_>>,
) -> Option<MicupError> {
    let f = frame?;
    let code: u16 = f.code.into();
    let reason = f.reason.as_ref();
    match code {
        4004 => Some(MicupError::InvalidToken(format!(
            "Gateway Close 4004 (Authentication Failed): {reason}"
        ))),
        4010..=4014 => Some(MicupError::Gateway(format!(
            "Gateway Close {code}: {reason}"
        ))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_tungstenite::tungstenite::protocol::CloseFrame;

    #[test]
    fn test_gateway_voice_state_join_and_leave_serialization() {
        let join = GatewayVoiceState::join(10, 20, false, true, false);
        let join_json = serde_json::to_value(&join).unwrap();
        assert_eq!(join_json["guild_id"], "10");
        assert_eq!(join_json["channel_id"], "20");
        assert!(join_json.get("connection_id").is_none());

        let leave = GatewayVoiceState::leave(10).with_connection_id("conn_99");
        let leave_json = serde_json::to_value(&leave).unwrap();
        assert!(leave_json["channel_id"].is_null());
        assert_eq!(leave_json["connection_id"], "conn_99");
    }

    #[test]
    fn test_normalize_gateway_url() {
        assert_eq!(
            normalize_gateway_url("wss://gateway.micup.gg"),
            "wss://gateway.micup.gg/?v=10&encoding=json"
        );
        assert_eq!(
            normalize_gateway_url("wss://gateway.micup.gg/?compress=zlib-stream"),
            "wss://gateway.micup.gg/?compress=zlib-stream&v=10&encoding=json"
        );
        assert_eq!(
            normalize_gateway_url("wss://gateway.micup.gg/?v=10&encoding=json"),
            "wss://gateway.micup.gg/?v=10&encoding=json"
        );
    }

    #[test]
    fn test_close_frame_fatal_error() {
        let auth_err = CloseFrame {
            code: 4004u16.into(),
            reason: "invalid token".into(),
        };
        assert!(matches!(
            close_frame_fatal_error(Some(&auth_err)),
            Some(MicupError::InvalidToken(_))
        ));

        let intent_err = CloseFrame {
            code: 4014u16.into(),
            reason: "disallowed intents".into(),
        };
        assert!(matches!(
            close_frame_fatal_error(Some(&intent_err)),
            Some(MicupError::Gateway(_))
        ));

        let transient = CloseFrame {
            code: 4000u16.into(),
            reason: "unknown".into(),
        };
        assert!(close_frame_fatal_error(Some(&transient)).is_none());
    }
}
