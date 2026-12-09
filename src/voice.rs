//! Micup Ses ve Canlı Ses Aktarımı (Voice Gateway + LiveKit WebRTC).
//!
//! Micup'ın çoklu ses oturumu protokolünü (`Opcode 4` + `connection_id` + `VOICE_SERVER_UPDATE`)
//! doğrudan yönetir ve `livekit` (`libwebrtc`) üzerinden 48 kHz stereo PCM veya FFmpeg akışını
//! yayınlar.
//!
//! # Özellikler
//! - Aynı sunucuda birden fazla ses kanalına eşzamanlı bağlanma (`connection_id` izolasyonu)
//! - `VOICE_STATE_UPDATE` ve `VOICE_SERVER_UPDATE` korelasyonu (JWT `video.room` eşleştirmesi dahil)
//! - `https://` -> `wss://` LiveKit uç nokta normalleştirmesi
//! - Otomatik `NativeAudioSource` (48 kHz, stereo) + `LocalAudioTrack` yayını
//! - Çarpışma/bozulma önleyici headroom (`0.58`) ve gerçek zamanlı ses seviyesi kontrolü
//! - FFmpeg ve ham `AsyncRead` PCM akışları için duraklatma (`pause`/`resume`), durdurma (`stop`) ve `seek` desteği

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use base64::Engine as _;
use tokio::sync::{oneshot, Notify};

use crate::error::MicupError;
use crate::events::{GatewayErrorEvent, ReadyEvent, VoiceServerUpdate, VoiceState};
use crate::gateway::ShardSender;
#[cfg(feature = "voice")]
use crate::gateway::GatewayVoiceState;
#[cfg(any(feature = "voice", test))]
use crate::models::Id;

#[cfg(feature = "voice")]
use std::borrow::Cow;
#[cfg(feature = "voice")]
use tokio::io::{AsyncRead, AsyncReadExt};
#[cfg(feature = "voice")]
use tokio::process::Command;
#[cfg(feature = "voice")]
use tokio::sync::{mpsc, Mutex as AsyncMutex};
#[cfg(feature = "voice")]
use tracing::{debug, info, warn};

#[cfg(feature = "voice")]
use livekit::options::{AudioEncoding, TrackPublishOptions};
#[cfg(feature = "voice")]
use livekit::prelude::{
    ConnectionState, LocalAudioTrack, LocalTrack, Room, RoomEvent, RoomOptions, TrackSource,
};
#[cfg(feature = "voice")]
use livekit::webrtc::audio_frame::AudioFrame;
#[cfg(feature = "voice")]
use livekit::webrtc::audio_source::native::NativeAudioSource;
#[cfg(feature = "voice")]
use livekit::webrtc::audio_source::{AudioSourceOptions, RtcAudioSource};

/// Varsayılan ses örnekleme hızı (48 kHz).
pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;
/// Varsayılan kanal sayısı (Stereo).
pub const DEFAULT_NUM_CHANNELS: u32 = 2;
/// Varsayılan LiveKit iç tampon süresi (ms; 10'un katı olmalıdır).
pub const DEFAULT_QUEUE_SIZE_MS: u32 = 200;
/// Varsayılan headroom kazancı (-4.7 dB; WebRTC limiter clipping'ini önler).
pub const DEFAULT_HEADROOM: f32 = 0.58;
/// 48 kHz stereo 20 ms çerçevedeki örnek sayısı (kanal başına 960 = toplam 1920 i16 = 3840 bayt).
pub const FRAME_20MS_SAMPLES: usize = 960 * 2;

/// Sunucu ve ses kanalı kimliği ikilisi `(guild_id, channel_id)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceSessionKey {
    pub guild_id: u64,
    pub channel_id: u64,
}

impl VoiceSessionKey {
    pub const fn new(guild_id: u64, channel_id: u64) -> Self {
        Self {
            guild_id,
            channel_id,
        }
    }
}

/// LiveKit track kaynak türü seçimi (`voice` feature'ı olmadan da kullanılabilir).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum VoiceTrackSource {
    #[default]
    Microphone,
    ScreenShareAudio,
    Unknown,
}

/// Ses kanalına katılma ve LiveKit ses akışı yapılandırma seçenekleri.
#[derive(Clone, Debug)]
pub struct VoiceJoinOptions {
    pub self_mute: bool,
    pub self_deaf: bool,
    pub self_video: bool,
    pub self_stream: bool,
    pub sample_rate: u32,
    pub num_channels: u32,
    pub queue_size_ms: u32,
    pub headroom: f32,
    pub timeout: Duration,
    pub auto_subscribe: bool,
    pub echo_cancellation: bool,
    pub noise_suppression: bool,
    pub auto_gain_control: bool,
    pub track_name: String,
    pub track_source: VoiceTrackSource,
    pub max_bitrate: Option<u64>,
    /// Opus DTX (`usedtx`): stereo müzikte WebRTC SDP BUNDLE çakışmasını önlemek için varsayılan `false`.
    pub dtx: bool,
    /// Opus RED paket yedekliliği (`red`): müzik modunda temiz stereo için varsayılan `false`.
    pub red: bool,
    /// LiveKit single PeerConnection modu. `livekit 0.12`'de `true` olduğunda `stereo=1` SDP
    /// munging nedeniyle BUNDLE codec çakışması oluşabildiğinden varsayılan `false` (çift PC) kullanılır.
    pub single_peer_connection: bool,
}

impl Default for VoiceJoinOptions {
    fn default() -> Self {
        Self {
            self_mute: false,
            self_deaf: false,
            self_video: false,
            self_stream: false,
            sample_rate: DEFAULT_SAMPLE_RATE,
            num_channels: DEFAULT_NUM_CHANNELS,
            queue_size_ms: DEFAULT_QUEUE_SIZE_MS,
            headroom: DEFAULT_HEADROOM,
            timeout: Duration::from_secs(20),
            auto_subscribe: false,
            echo_cancellation: false,
            noise_suppression: false,
            auto_gain_control: false,
            track_name: "micup-audio".to_string(),
            track_source: VoiceTrackSource::Microphone,
            max_bitrate: Some(128_000),
            dtx: false,
            red: true,
            single_peer_connection: false,
        }
    }
}

impl VoiceJoinOptions {
    /// Müzik botları için önerilen ayarlar (`self_deaf = true`, `auto_subscribe = false`, `queue_size_ms = 1000`, `dtx = false`, `red = false`).
    pub fn music() -> Self {
        Self {
            self_deaf: true,
            auto_subscribe: false,
            queue_size_ms: 1000,
            track_name: "music".to_string(),
            dtx: false,
            red: false,
            ..Self::default()
        }
    }

    /// Çift yönlü ses / dinleme ve konuşma botları için ayarlar (`self_deaf = false`, `auto_subscribe = true`).
    pub fn conversational() -> Self {
        Self {
            self_deaf: false,
            auto_subscribe: true,
            ..Self::default()
        }
    }

    pub fn self_mute(mut self, muted: bool) -> Self {
        self.self_mute = muted;
        self
    }

    pub fn self_deaf(mut self, deafened: bool) -> Self {
        self.self_deaf = deafened;
        self
    }

    pub fn self_video(mut self, video: bool) -> Self {
        self.self_video = video;
        self
    }

    pub fn headroom(mut self, headroom: f32) -> Self {
        self.headroom = headroom.clamp(0.0, 2.0);
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn queue_size_ms(mut self, ms: u32) -> Self {
        self.queue_size_ms = normalize_queue_size_ms(ms);
        self
    }

    pub fn dtx(mut self, enabled: bool) -> Self {
        self.dtx = enabled;
        self
    }

    pub fn red(mut self, enabled: bool) -> Self {
        self.red = enabled;
        self
    }

    pub fn single_peer_connection(mut self, enabled: bool) -> Self {
        self.single_peer_connection = enabled;
        self
    }
}

/// FFmpeg üzerinden ses oynatma seçenekleri.
#[derive(Clone, Debug, Default)]
pub struct FfmpegPlayOptions {
    /// Başlangıç atlama süresi (saniye).
    pub seek_seconds: f64,
    /// İlk ses seviyesi (`1.0` = %100).
    pub initial_volume: Option<f32>,
    /// Özel FFmpeg ses filtresi (`-af`, örn. `"bass=g=5"` veya `"atempo=1.25"`).
    pub audio_filter: Option<String>,
    /// Giriş özel FFmpeg bayrakları (`-headers` vb.; giriş `-i`'den önce eklenir).
    pub input_args: Vec<String>,
    /// Akış bittiğinde sonuna eklenecek sessiz kuyruk çerçevesi sayısı (varsayılan: 5 çerçeve = 100 ms).
    pub silence_tail_frames: Option<usize>,
    /// Yeni akışı başlatmadan önce mevcut `NativeAudioSource` tamponunun akması için beklenecek süre (ms).
    /// Kesintisiz (gapless) parça / loop geçişlerinde son ~150-200 ms sesin kesilmesini önler (varsayılan: 0).
    pub drain_ms_before_replace: u64,
    /// `true` olduğunda mevcut `NativeAudioSource` tamponunu silmeden (`clear_buffer` çağırmadan)
    /// yeni akışı önceki parçanın arkasına ekler (doğal parça sonu geçişleri için).
    pub gapless: bool,
}

/// `NativeAudioSource` kısıtı gereği tampon süresini 10'un katına yuvarlar.
pub fn normalize_queue_size_ms(ms: u32) -> u32 {
    if ms == 0 {
        0
    } else {
        ms.div_ceil(10).saturating_mul(10)
    }
}

/// LiveKit WebSocket uç nokta adresini normalleştirir (`https://` -> `wss://`, `http://` -> `ws://`).
pub fn normalize_livekit_url(endpoint: &str) -> String {
    let trimmed = endpoint.trim();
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

/// LiveKit JWT token gövdesinden `video.room` alanını çözer (imza doğrulaması yapmadan sadece yönlendirme eşleşmesi için okur).
pub fn parse_jwt_room_claim(token: &str) -> Option<String> {
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload_b64 = parts.next()?;
    let _sig = parts.next()?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload_b64))
        .ok()?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    val.get("video")
        .and_then(|v| v.get("room"))
        .and_then(|r| r.as_str())
        .map(str::to_string)
}

/// JWT `video.room` değerinin ilgili Micup sunucu/kanal çiftine uyup uymadığını denetler.
pub fn jwt_room_matches(token: &str, guild_id: u64, channel_id: u64) -> bool {
    let Some(room) = parse_jwt_room_claim(token) else {
        return false;
    };
    let expected_micup = format!("guild_{guild_id}_channel_{channel_id}");
    let expected_dash = format!("{guild_id}-{channel_id}");
    let expected_colon = format!("{guild_id}:{channel_id}");
    let ch_str = channel_id.to_string();
    room == expected_micup
        || room == expected_dash
        || room == expected_colon
        || room == ch_str
        || room.ends_with(&format!("_{channel_id}"))
}

/// 16-bit interleaved PCM örneklerini ses seviyesi ve headroom çarpanı uygulayarak ölçekler.
pub fn scale_pcm_i16(input: &[i16], volume: f32, headroom: f32, out: &mut Vec<i16>) {
    out.clear();
    let gain = (volume.clamp(0.0, 2.0)) * (headroom.clamp(0.0, 2.0));
    if (gain - 1.0).abs() <= f32::EPSILON {
        out.extend_from_slice(input);
        return;
    }
    if gain <= 0.0001 {
        out.resize(input.len(), 0);
        return;
    }
    out.reserve(input.len());
    for &sample in input {
        let scaled = ((sample as f32) * gain).round();
        let clamped = scaled.clamp(i16::MIN as f32, i16::MAX as f32) as i16;
        out.push(clamped);
    }
}

struct PendingJoin {
    guild_id: u64,
    channel_id: u64,
    tx: oneshot::Sender<Result<VoiceServerUpdate, MicupError>>,
}

struct ManagerState {
    bot_user_id: Option<u64>,
    known_connections: HashMap<VoiceSessionKey, String>,
    pending_joins: Vec<PendingJoin>,
    #[cfg(feature = "voice")]
    connections: HashMap<VoiceSessionKey, Arc<VoiceConnection>>,
}

/// Oynatılan bir ses akışının gerçek zamanlı kontrol kolu.
#[derive(Clone)]
pub struct PlaybackHandle {
    paused: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    volume_bits: Arc<AtomicU32>,
    played_ms: Arc<AtomicU64>,
    notify: Arc<Notify>,
    done_rx: tokio::sync::watch::Receiver<Option<Result<(), String>>>,
}

impl PlaybackHandle {
    /// Akışı duraklatır (`pause`).
    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Duraklatılmış akışı kaldığı yerden sürdürür.
    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Akışın duraklatılıp duraklatılmadığını döndürür.
    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    /// Akışı kalıcı olarak durdurur.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Akışın durdurulmuş veya bitmiş olup olmadığını kontrol eder.
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst) || self.done_rx.borrow().is_some()
    }

    /// Oynatma ses seviyesini ayarlar (`0.0` .. `2.0`, varsayılan `1.0`).
    pub fn set_volume(&self, volume: f32) {
        let clamped = volume.clamp(0.0, 2.0);
        self.volume_bits.store(clamped.to_bits(), Ordering::SeqCst);
    }

    /// Mevcut ses seviyesini döndürür.
    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::SeqCst))
    }

    /// Şimdiye kadar LiveKit'e aktarılan yaklaşık süreyi (ms) döndürür.
    pub fn played_ms(&self) -> u64 {
        self.played_ms.load(Ordering::Relaxed)
    }

    /// Ses akışı tamamlanana veya hata ile sonlanana kadar bekler.
    pub async fn wait(&mut self) -> Result<(), MicupError> {
        loop {
            if let Some(ref res) = *self.done_rx.borrow() {
                return match res {
                    Ok(()) => Ok(()),
                    Err(msg) => Err(MicupError::Voice(msg.clone())),
                };
            }
            if self.done_rx.changed().await.is_err() {
                return Ok(());
            }
        }
    }
}

/// Arka planda ön-ısıtılmış (ilk PCM kareleri çözülmüş) FFmpeg akışı.
/// `Drop` edildiğinde alt FFmpeg süreci `kill_on_drop(true)` sayesinde otomatik sonlanır.
#[cfg(feature = "voice")]
pub struct PrewarmedFfmpeg {
    child: tokio::process::Child,
    reader: tokio::io::BufReader<tokio::process::ChildStdout>,
    stderr: Option<tokio::process::ChildStderr>,
    pre_roll: std::collections::VecDeque<Vec<u8>>,
    eof_reached: bool,
}

/// Tekil bir Micup ses kanalı + LiveKit oda oturumu.
#[cfg(feature = "voice")]
pub struct VoiceConnection {
    guild_id: u64,
    channel_id: u64,
    connection_id: Arc<StdMutex<Option<String>>>,
    endpoint: String,
    room: Arc<Room>,
    migrated_room: AsyncMutex<Option<(String, Arc<Room>)>>,
    join_options: VoiceJoinOptions,
    source: NativeAudioSource,
    track: LocalAudioTrack,
    publication_sid: AsyncMutex<Option<livekit::id::TrackSid>>,
    shard_sender: Option<ShardSender>,
    manager_state: Option<Arc<StdMutex<ManagerState>>>,
    sample_rate: u32,
    num_channels: u32,
    volume_bits: Arc<AtomicU32>,
    headroom_bits: Arc<AtomicU32>,
    active_playback: AsyncMutex<Option<PlaybackHandle>>,
    closed: AtomicBool,
    event_task: AsyncMutex<Option<tokio::task::JoinHandle<()>>>,
}

#[cfg(feature = "voice")]
impl VoiceConnection {
    /// Micup Gateway'den gelen `VoiceServerUpdate` bilgileriyle LiveKit odasına bağlanır
    /// ve stereo 48 kHz ses track'i yayınlar.
    pub async fn connect_from_server_update(
        update: &VoiceServerUpdate,
        options: VoiceJoinOptions,
        shard_sender: Option<ShardSender>,
    ) -> Result<Arc<Self>, MicupError> {
        let guild_id = update.guild_id.map(|g| g.get()).unwrap_or(0);
        let channel_id = update.channel_id.get();
        let endpoint = normalize_livekit_url(update.endpoint());
        if endpoint.is_empty() || update.token().trim().is_empty() {
            return Err(MicupError::Voice(
                "VoiceServerUpdate geçerli endpoint veya LiveKit token içermiyor".to_string(),
            ));
        }

        let mut room_opts = RoomOptions::default();
        room_opts.auto_subscribe = options.auto_subscribe;
        room_opts.single_peer_connection = options.single_peer_connection;

        let (room, events) = Room::connect(&endpoint, update.token(), room_opts)
            .await
            .map_err(|e| MicupError::Voice(format!("LiveKit oda bağlantısı kurulamadı: {e}")))?;

        let sample_rate = options.sample_rate.max(8_000);
        let num_channels = options.num_channels.clamp(1, 2);
        let queue_size_ms = normalize_queue_size_ms(options.queue_size_ms);

        let audio_opts = AudioSourceOptions {
            echo_cancellation: options.echo_cancellation,
            noise_suppression: options.noise_suppression,
            auto_gain_control: options.auto_gain_control,
        };

        let source = NativeAudioSource::new(audio_opts, sample_rate, num_channels, queue_size_ms);
        let track =
            LocalAudioTrack::create_audio_track(&options.track_name, RtcAudioSource::Native(source.clone()));

        let publish_opts = TrackPublishOptions {
            source: match options.track_source {
                VoiceTrackSource::Microphone => TrackSource::Microphone,
                VoiceTrackSource::ScreenShareAudio => TrackSource::ScreenshareAudio,
                VoiceTrackSource::Unknown => TrackSource::Unknown,
            },
            audio_encoding: options
                .max_bitrate
                .map(|bitrate| AudioEncoding { max_bitrate: bitrate }),
            dtx: options.dtx,
            red: options.red,
            ..Default::default()
        };

        let pub_info = room
            .local_participant()
            .publish_track(LocalTrack::Audio(track.clone()), publish_opts)
            .await
            .map_err(|e| MicupError::Voice(format!("LiveKit ses track yayını başarısız: {e}")))?;

        let pub_sid = pub_info.sid();
        info!(
            guild_id = guild_id,
            channel_id = channel_id,
            endpoint = %endpoint,
            track_sid = %pub_sid,
            "LiveKit ses bağlantısı ve yerel ses yayını başlatıldı"
        );

        let conn_id = if update.connection_id.is_empty() {
            None
        } else {
            Some(update.connection_id.clone())
        };

        let room_arc = Arc::new(room);
        let headroom = options.headroom.clamp(0.0, 2.0);
        let conn = Arc::new(Self {
            guild_id,
            channel_id,
            connection_id: Arc::new(StdMutex::new(conn_id)),
            endpoint,
            room: room_arc,
            migrated_room: AsyncMutex::new(None),
            join_options: options,
            source,
            track,
            publication_sid: AsyncMutex::new(Some(pub_sid)),
            shard_sender,
            manager_state: None,
            sample_rate,
            num_channels,
            volume_bits: Arc::new(AtomicU32::new(1.0_f32.to_bits())),
            headroom_bits: Arc::new(AtomicU32::new(headroom.to_bits())),
            active_playback: AsyncMutex::new(None),
            closed: AtomicBool::new(false),
            event_task: AsyncMutex::new(None),
        });

        conn.spawn_event_monitor(events).await;
        Ok(conn)
    }

    /// Yeni bir `VOICE_SERVER_UPDATE` geldiğinde (ör. LiveKit SFU sunucu taşınması veya kopma)
    /// yeni LiveKit odasına bağlanır ve mevcut `LocalAudioTrack` (aynı `NativeAudioSource`)
    /// yayınını aktif ses akışını kesmeden yeni odaya taşır.
    pub async fn migrate_to_server_update(
        &self,
        update: &VoiceServerUpdate,
    ) -> Result<(), MicupError> {
        if self.is_closed() {
            return Err(MicupError::Voice("Ses bağlantısı kapatılmış".to_string()));
        }
        let new_endpoint = normalize_livekit_url(update.endpoint());
        if new_endpoint.is_empty() || update.token().trim().is_empty() {
            return Err(MicupError::Voice(
                "Taşınma VoiceServerUpdate geçerli endpoint veya token içermiyor".to_string(),
            ));
        }

        let mut room_opts = RoomOptions::default();
        room_opts.auto_subscribe = self.join_options.auto_subscribe;
        room_opts.single_peer_connection = self.join_options.single_peer_connection;

        let (new_room, new_events) = Room::connect(&new_endpoint, update.token(), room_opts)
            .await
            .map_err(|e| {
                MicupError::Voice(format!("LiveKit taşınma bağlantısı kurulamadı: {e}"))
            })?;

        let publish_opts = TrackPublishOptions {
            source: match self.join_options.track_source {
                VoiceTrackSource::Microphone => TrackSource::Microphone,
                VoiceTrackSource::ScreenShareAudio => TrackSource::ScreenshareAudio,
                VoiceTrackSource::Unknown => TrackSource::Unknown,
            },
            audio_encoding: self
                .join_options
                .max_bitrate
                .map(|bitrate| AudioEncoding { max_bitrate: bitrate }),
            dtx: self.join_options.dtx,
            red: self.join_options.red,
            ..Default::default()
        };

        let pub_info = new_room
            .local_participant()
            .publish_track(LocalTrack::Audio(self.track.clone()), publish_opts)
            .await
            .map_err(|e| {
                MicupError::Voice(format!("LiveKit taşınma track yayını başarısız: {e}"))
            })?;
        let new_sid = pub_info.sid();

        // Eski odadaki yayını ve bağlantıyı temizle
        let old_sid = self.publication_sid.lock().await.replace(new_sid.clone());
        let old_room = {
            let mut guard = self.migrated_room.lock().await;
            let prev = guard
                .as_ref()
                .map(|(_, r)| Arc::clone(r))
                .unwrap_or_else(|| Arc::clone(&self.room));
            *guard = Some((new_endpoint.clone(), Arc::new(new_room)));
            prev
        };
        if let Some(sid) = old_sid {
            let _ = old_room.local_participant().unpublish_track(&sid).await;
        }
        let _ = old_room.close().await;

        if !update.connection_id.is_empty() {
            if let Ok(mut cid_guard) = self.connection_id.lock() {
                *cid_guard = Some(update.connection_id.clone());
            }
        }
        if let Some(old_task) = self.event_task.lock().await.take() {
            old_task.abort();
        }
        self.spawn_event_monitor(new_events).await;

        info!(
            guild_id = self.guild_id,
            channel_id = self.channel_id,
            endpoint = %new_endpoint,
            track_sid = %new_sid,
            "LiveKit ses oturumu yeni sunucuya kesintisiz taşındı"
        );
        Ok(())
    }

    async fn spawn_event_monitor(&self, mut events: mpsc::UnboundedReceiver<RoomEvent>) {
        let guild_id = self.guild_id;
        let channel_id = self.channel_id;
        let handle = tokio::spawn(async move {
            while let Some(ev) = events.recv().await {
                match ev {
                    RoomEvent::Connected { .. } => {
                        debug!(guild_id, channel_id, "LiveKit odasına bağlanıldı");
                    }
                    RoomEvent::Reconnecting => {
                        warn!(guild_id, channel_id, "LiveKit bağlantısı yenileniyor...");
                    }
                    RoomEvent::Reconnected => {
                        info!(guild_id, channel_id, "LiveKit bağlantısı yeniden kuruldu");
                    }
                    RoomEvent::Disconnected { reason } => {
                        info!(guild_id, channel_id, reason = ?reason, "LiveKit oda bağlantısı kapandı");
                        break;
                    }
                    RoomEvent::ConnectionStateChanged(state) => {
                        debug!(guild_id, channel_id, state = ?state, "LiveKit bağlantı durumu değişti");
                    }
                    _ => {}
                }
            }
        });
        *self.event_task.lock().await = Some(handle);
    }

    pub fn guild_id(&self) -> u64 {
        self.guild_id
    }

    pub fn channel_id(&self) -> u64 {
        self.channel_id
    }

    pub fn connection_id(&self) -> Option<String> {
        self.connection_id
            .lock()
            .ok()
            .and_then(|g| g.clone())
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    pub fn room(&self) -> &Room {
        &self.room
    }

    pub fn audio_source(&self) -> &NativeAudioSource {
        &self.source
    }

    pub fn audio_track(&self) -> &LocalAudioTrack {
        &self.track
    }

    pub fn connection_state(&self) -> ConnectionState {
        self.room.connection_state()
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// LiveKit odasından gelen olayları dinlemek için yeni bir alıcı akışı başlatır.
    pub fn subscribe_room_events(&self) -> mpsc::UnboundedReceiver<RoomEvent> {
        self.room.subscribe()
    }

    /// Odaya ek bir yerel ses veya kamera/video track'i yayınlar.
    pub async fn publish_track(
        &self,
        track: LocalTrack,
        options: TrackPublishOptions,
    ) -> Result<livekit::publication::LocalTrackPublication, MicupError> {
        self.room
            .local_participant()
            .publish_track(track, options)
            .await
            .map_err(|e| MicupError::Voice(format!("LiveKit track yayını başarısız: {e}")))
    }

    /// Ses seviyesini anlık olarak günceller (`0.0` .. `2.0`, varsayılan `1.0`).
    pub fn set_volume(&self, volume: f32) {
        self.volume_bits
            .store(volume.clamp(0.0, 2.0).to_bits(), Ordering::SeqCst);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::SeqCst))
    }

    /// Headroom kazancını günceller (`0.0` .. `2.0`, varsayılan `0.58`).
    pub fn set_headroom(&self, headroom: f32) {
        self.headroom_bits
            .store(headroom.clamp(0.0, 2.0).to_bits(), Ordering::SeqCst);
    }

    /// LiveKit ses tamponunu temizler (anında susturma / atlama için).
    pub fn clear_buffer(&self) {
        self.source.clear_buffer();
    }

    /// 16-bit interleaved PCM örneklerini LiveKit ses kaynağına iter.
    pub async fn push_pcm_i16(&self, samples: &[i16]) -> Result<(), MicupError> {
        if self.is_closed() {
            return Err(MicupError::Voice("Ses bağlantısı kapatılmış".to_string()));
        }
        if samples.is_empty() {
            return Ok(());
        }
        let channels = self.num_channels as usize;
        if !samples.len().is_multiple_of(channels) {
            return Err(MicupError::Voice(
                "PCM veri uzunluğu kanal sayısının katı olmalıdır".to_string(),
            ));
        }

        let volume = f32::from_bits(self.volume_bits.load(Ordering::Relaxed));
        let headroom = f32::from_bits(self.headroom_bits.load(Ordering::Relaxed));
        let mut scaled = Vec::new();
        scale_pcm_i16(samples, volume, headroom, &mut scaled);

        let frame = AudioFrame {
            data: Cow::Borrowed(&scaled),
            sample_rate: self.sample_rate,
            num_channels: self.num_channels,
            samples_per_channel: (scaled.len() / channels) as u32,
        };

        self.source
            .capture_frame(&frame)
            .await
            .map_err(|e| MicupError::Voice(format!("PCM çerçevesi aktarılamadı: {e}")))
    }

    /// Gateway üzerinden kendi mikrofon/sağırlaştırma/kamera/yayın durumunu günceller.
    pub fn update_gateway_state(
        &self,
        self_mute: bool,
        self_deaf: bool,
        self_video: bool,
        self_stream: bool,
    ) -> Result<(), MicupError> {
        let Some(ref sender) = self.shard_sender else {
            return Err(MicupError::Gateway(
                "ShardSender bağlı değil; Gateway güncellemesi gönderilemedi".to_string(),
            ));
        };
        let cid = self.connection_id();
        sender.join_voice_with_connection(
            self.guild_id,
            self.channel_id,
            cid.as_deref(),
            self_mute,
            self_deaf,
            self_video,
            self_stream,
        )
    }

    /// O an aktif bir oynatma varsa durdurur.
    pub async fn stop_playback(&self) {
        let existing = self.active_playback.lock().await.take();
        if let Some(handle) = existing {
            handle.stop();
        }
        self.source.clear_buffer();
    }

    fn build_ffmpeg_command(&self, input: &str, options: &FfmpegPlayOptions) -> Command {
        let mut cmd = Command::new("ffmpeg");
        cmd.kill_on_drop(true);
        cmd.arg("-hide_banner").arg("-loglevel").arg("error");

        for arg in &options.input_args {
            cmd.arg(arg);
        }
        if input.starts_with("http://") || input.starts_with("https://") {
            cmd.args([
                "-reconnect",
                "1",
                "-reconnect_streamed",
                "1",
                "-reconnect_delay_max",
                "5",
            ]);
        }
        if options.seek_seconds > 0.05 {
            cmd.arg("-ss").arg(format!("{:.3}", options.seek_seconds));
        }

        cmd.arg("-i").arg(input);
        cmd.arg("-vn");
        if let Some(ref filter) = options.audio_filter {
            if !filter.trim().is_empty() {
                cmd.arg("-af").arg(filter);
            }
        }
        cmd.args([
            "-f",
            "s16le",
            "-acodec",
            "pcm_s16le",
            "-ar",
            &self.sample_rate.to_string(),
            "-ac",
            &self.num_channels.to_string(),
            "pipe:1",
        ]);
        cmd.stdout(std::process::Stdio::piped());
        cmd.stderr(std::process::Stdio::piped());
        cmd
    }

    /// Sıradaki parça için FFmpeg sürecini arka planda başlatıp ilk ~300 ms (15 kare) PCM'i önden çözer.
    /// Mevcut oynatmayı etkilemez; `play_prewarmed_ffmpeg` ile ~0 ms boşlukla (gapless) devreye alınır.
    pub async fn prewarm_ffmpeg(
        &self,
        input: &str,
        options: &FfmpegPlayOptions,
    ) -> Result<PrewarmedFfmpeg, MicupError> {
        if self.is_closed() {
            return Err(MicupError::Voice("Ses bağlantısı kapatılmış".to_string()));
        }
        let mut cmd = self.build_ffmpeg_command(input, options);
        let mut child = cmd.spawn().map_err(|e| {
            MicupError::Voice(format!(
                "ön-ısıtma ffmpeg başlatılamadı: {e}"
            ))
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            MicupError::Voice("ön-ısıtma ffmpeg stdout akışı alınamadı".to_string())
        })?;
        let stderr = child.stderr.take();
        let mut reader = tokio::io::BufReader::with_capacity(64 * 1024, stdout);

        let channels = self.num_channels as usize;
        let frame_samples_per_ch = (self.sample_rate / 50).max(1) as usize;
        let chunk_bytes_len = frame_samples_per_ch * channels * 2;
        let mut byte_buf = vec![0u8; chunk_bytes_len];
        const PREWARM_FRAMES: usize = 8; // 160 ms hazır PCM (hızlı ön-ısıtma + kesintisiz başlangıç)
        let mut pre_roll = std::collections::VecDeque::with_capacity(PREWARM_FRAMES);
        let mut eof_reached = false;

        let read_fut = async {
            for _ in 0..PREWARM_FRAMES {
                let mut read_total = 0;
                while read_total < chunk_bytes_len {
                    match reader.read(&mut byte_buf[read_total..]).await {
                        Ok(0) => {
                            eof_reached = true;
                            break;
                        }
                        Ok(n) => read_total += n,
                        Err(e) => return Err(MicupError::Voice(format!("Ön-ısıtma PCM okuma hatası: {e}"))),
                    }
                }
                if read_total == 0 {
                    eof_reached = true;
                    break;
                }
                if read_total < chunk_bytes_len {
                    byte_buf[read_total..].fill(0);
                }
                pre_roll.push_back(byte_buf.clone());
                if eof_reached {
                    break;
                }
            }
            Ok::<(), MicupError>(())
        };

        match tokio::time::timeout(Duration::from_secs(10), read_fut).await {
            Ok(Ok(())) if !pre_roll.is_empty() => Ok(PrewarmedFfmpeg {
                child,
                reader,
                stderr,
                pre_roll,
                eof_reached,
            }),
            Ok(Ok(())) => Err(MicupError::Voice("Ön-ısıtma akışı boş döndü".to_string())),
            Ok(Err(e)) => Err(e),
            Err(_) => Err(MicupError::Voice("Ön-ısıtma zaman aşımına uğradı".to_string())),
        }
    }

    /// Önceden `prewarm_ffmpeg` ile hazırlanmış akışı anında başlatır.
    /// `gapless == true` olduğunda LiveKit ses tamponunu silmeden (`clear_buffer` çağırmadan)
    /// doğrudan önceki parçanın son karesinin arkasına ekler.
    pub async fn play_prewarmed_ffmpeg(
        self: &Arc<Self>,
        prewarmed: PrewarmedFfmpeg,
        initial_volume: Option<f32>,
        silence_tail_frames: usize,
        gapless: bool,
    ) -> Result<PlaybackHandle, MicupError> {
        if self.is_closed() {
            return Err(MicupError::Voice("Ses bağlantısı kapatılmış".to_string()));
        }
        if gapless {
            if let Some(existing) = self.active_playback.lock().await.take() {
                existing.stop();
            }
        } else {
            self.stop_playback().await;
        }
        let handle = self
            .spawn_pcm_pump(
                prewarmed.reader,
                Some(prewarmed.child),
                prewarmed.stderr,
                initial_volume,
                silence_tail_frames,
                Some((prewarmed.pre_roll, prewarmed.eof_reached)),
            )
            .await;
        Ok(handle)
    }

    /// FFmpeg ile bir URL veya yerel dosyayı 48 kHz stereo PCM'e dönüştürüp LiveKit odasında çalar.
    ///
    /// Önceki aktif oynatma varsa otomatik durdurulur.
    pub async fn play_ffmpeg(
        self: &Arc<Self>,
        input: &str,
        options: FfmpegPlayOptions,
    ) -> Result<PlaybackHandle, MicupError> {
        if self.is_closed() {
            return Err(MicupError::Voice("Ses bağlantısı kapatılmış".to_string()));
        }

        if options.drain_ms_before_replace > 0 {
            let has_running = self
                .active_playback
                .lock()
                .await
                .as_ref()
                .is_some_and(|h| !h.is_stopped());
            if !has_running {
                tokio::time::sleep(Duration::from_millis(
                    options.drain_ms_before_replace.min(500),
                ))
                .await;
            }
        }

        if options.gapless {
            if let Some(existing) = self.active_playback.lock().await.take() {
                existing.stop();
            }
        } else {
            self.stop_playback().await;
        }

        let mut cmd = self.build_ffmpeg_command(input, &options);
        let mut child = cmd.spawn().map_err(|e| {
            MicupError::Voice(format!(
                "ffmpeg başlatılamadı (sistemde kurulu mu?): {e}"
            ))
        })?;
        let stdout = child.stdout.take().ok_or_else(|| {
            MicupError::Voice("ffmpeg stdout akışı alınamadı".to_string())
        })?;
        let stderr = child.stderr.take();

        let handle = self
            .spawn_pcm_pump(
                stdout,
                Some(child),
                stderr,
                options.initial_volume,
                options.silence_tail_frames.unwrap_or(5),
                None,
            )
            .await;

        Ok(handle)
    }

    /// Ham 16-bit little-endian stereo PCM (`s16le`) sağlayan herhangi bir `AsyncRead` akışını LiveKit odasında çalar.
    pub async fn play_pcm_reader<R>(
        self: &Arc<Self>,
        reader: R,
        initial_volume: Option<f32>,
    ) -> Result<PlaybackHandle, MicupError>
    where
        R: AsyncRead + Unpin + Send + 'static,
    {
        if self.is_closed() {
            return Err(MicupError::Voice("Ses bağlantısı kapatılmış".to_string()));
        }
        self.stop_playback().await;
        Ok(self
            .spawn_pcm_pump(reader, None, None, initial_volume, 5, None)
            .await)
    }

    async fn spawn_pcm_pump<R>(
        self: &Arc<Self>,
        reader: R,
        mut child: Option<tokio::process::Child>,
        stderr: Option<tokio::process::ChildStderr>,
        initial_volume: Option<f32>,
        silence_tail_frames: usize,
        pre_loaded: Option<(std::collections::VecDeque<Vec<u8>>, bool)>,
    ) -> PlaybackHandle
    where
        R: AsyncRead + Unpin + Send + 'static,
    {
        if let Some(vol) = initial_volume {
            self.set_volume(vol);
        }

        let paused = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let notify = Arc::new(Notify::new());
        let played_ms = Arc::new(AtomicU64::new(0));
        let (done_tx, done_rx) = tokio::sync::watch::channel(None);

        let handle = PlaybackHandle {
            paused: Arc::clone(&paused),
            stopped: Arc::clone(&stopped),
            volume_bits: Arc::clone(&self.volume_bits),
            played_ms: Arc::clone(&played_ms),
            notify: Arc::clone(&notify),
            done_rx,
        };

        *self.active_playback.lock().await = Some(handle.clone());

        let stderr_task = stderr.map(|mut err_pipe| {
            tokio::spawn(async move {
                let mut buf = Vec::with_capacity(512);
                let mut tmp = [0u8; 512];
                while buf.len() < 2048 {
                    match err_pipe.read(&mut tmp).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let take = n.min(2048 - buf.len());
                            buf.extend_from_slice(&tmp[..take]);
                        }
                    }
                }
                String::from_utf8_lossy(&buf).trim().to_string()
            })
        });

        let conn = Arc::clone(self);
        tokio::spawn(async move {
            let mut reader = tokio::io::BufReader::with_capacity(64 * 1024, reader);
            let channels = conn.num_channels as usize;
            let frame_samples_per_ch = (conn.sample_rate / 50).max(1) as usize; // 20 ms
            let chunk_bytes_len = frame_samples_per_ch * channels * 2;
            let mut byte_buf = vec![0u8; chunk_bytes_len];
            let mut i16_buf = Vec::with_capacity(frame_samples_per_ch * channels);
            let mut scaled_buf = Vec::with_capacity(frame_samples_per_ch * channels);
            let mut final_res: Result<(), String> = Ok(());

            // Başlangıç jitter/kesilmelerini önlemek için ilk 5 kareyi (100 ms) önden tamponla
            // (prewarm_ffmpeg ile önceden doldurulmuşsa doğrudan hazır tamponu kullan)
            const PRE_ROLL_FRAMES: usize = 5;
            const FADE_IN_FRAMES: usize = 2; // 40 ms yumuşak başlangıç (tıklama/cızırtı önler)
            let (mut pre_roll, mut eof_reached) = match pre_loaded {
                Some((buf, eof)) => (buf, eof),
                None => (
                    std::collections::VecDeque::with_capacity(PRE_ROLL_FRAMES),
                    false,
                ),
            };

            if pre_roll.is_empty() && !eof_reached {
                for _ in 0..PRE_ROLL_FRAMES {
                    if stopped.load(Ordering::SeqCst) || conn.is_closed() || paused.load(Ordering::SeqCst) {
                        break;
                    }
                    let mut read_total = 0;
                    while read_total < chunk_bytes_len {
                        match tokio::select! {
                            biased;
                            _ = notify.notified() => {
                                if stopped.load(Ordering::SeqCst) || paused.load(Ordering::SeqCst) {
                                    break;
                                }
                                continue;
                            }
                            res = reader.read(&mut byte_buf[read_total..]) => res
                        } {
                            Ok(0) => {
                                eof_reached = true;
                                break;
                            }
                            Ok(n) => read_total += n,
                            Err(e) => {
                                final_res = Err(format!("PCM okuma hatası: {e}"));
                                break;
                            }
                        }
                    }
                    if final_res.is_err() || stopped.load(Ordering::SeqCst) || conn.is_closed() {
                        break;
                    }
                    if read_total == 0 {
                        eof_reached = true;
                        break;
                    }
                    if read_total < chunk_bytes_len {
                        byte_buf[read_total..].fill(0);
                    }
                    pre_roll.push_back(byte_buf.clone());
                    if eof_reached {
                        break;
                    }
                }
            }

            let mut fade_in_frame: usize = 0;

            loop {
                if stopped.load(Ordering::SeqCst) || conn.is_closed() || final_res.is_err() {
                    break;
                }

                if paused.load(Ordering::SeqCst) {
                    conn.source.clear_buffer();
                    fade_in_frame = 0;
                    notify.notified().await;
                    continue;
                }

                let has_frame = if let Some(cached) = pre_roll.pop_front() {
                    byte_buf.copy_from_slice(&cached);
                    true
                } else if eof_reached {
                    false
                } else {
                    let mut read_total = 0;
                    while read_total < chunk_bytes_len {
                        match tokio::select! {
                            biased;
                            _ = notify.notified() => {
                                if stopped.load(Ordering::SeqCst) || paused.load(Ordering::SeqCst) {
                                    break;
                                }
                                continue;
                            }
                            res = reader.read(&mut byte_buf[read_total..]) => res
                        } {
                            Ok(0) => {
                                eof_reached = true;
                                break;
                            }
                            Ok(n) => read_total += n,
                            Err(e) => {
                                final_res = Err(format!("PCM okuma hatası: {e}"));
                                break;
                            }
                        }
                    }
                    if stopped.load(Ordering::SeqCst) || conn.is_closed() {
                        break;
                    }
                    if paused.load(Ordering::SeqCst) {
                        continue;
                    }
                    if final_res.is_err() || read_total == 0 {
                        false
                    } else {
                        if read_total < chunk_bytes_len {
                            byte_buf[read_total..].fill(0);
                        }
                        true
                    }
                };

                if !has_frame {
                    break;
                }

                i16_buf.clear();
                for pair in byte_buf.as_chunks::<2>().0 {
                    i16_buf.push(i16::from_le_bytes(*pair));
                }

                let vol = f32::from_bits(conn.volume_bits.load(Ordering::Relaxed));
                let headroom = f32::from_bits(conn.headroom_bits.load(Ordering::Relaxed));
                scale_pcm_i16(&i16_buf, vol, headroom, &mut scaled_buf);

                // İlk 40 ms (2 kare) boyunca yumuşak fade-in uygula
                if fade_in_frame < FADE_IN_FRAMES {
                    let total_ramp_steps = (FADE_IN_FRAMES * frame_samples_per_ch).max(1) as f32;
                    let base_step = fade_in_frame * frame_samples_per_ch;
                    for s_idx in 0..frame_samples_per_ch {
                        let gain = ((base_step + s_idx + 1) as f32 / total_ramp_steps).min(1.0);
                        for ch in 0..channels {
                            let idx = s_idx * channels + ch;
                            if let Some(sample) = scaled_buf.get_mut(idx) {
                                *sample = (*sample as f32 * gain).round() as i16;
                            }
                        }
                    }
                    fade_in_frame += 1;
                }

                let frame = AudioFrame {
                    data: Cow::Borrowed(&scaled_buf),
                    sample_rate: conn.sample_rate,
                    num_channels: conn.num_channels,
                    samples_per_channel: frame_samples_per_ch as u32,
                };

                if let Err(e) = conn.source.capture_frame(&frame).await {
                    final_res = Err(format!("LiveKit capture_frame hatası: {e}"));
                    break;
                }

                played_ms.fetch_add(20, Ordering::Relaxed);
            }

            // Çıkışta tampon patlamasını önlemek için kısa sessizlik kuyruğu veya temizlik
            if stopped.load(Ordering::SeqCst) || conn.is_closed() {
                conn.source.clear_buffer();
            } else if final_res.is_ok() && silence_tail_frames > 0 {
                let silence = vec![0i16; frame_samples_per_ch * channels];
                let frame = AudioFrame {
                    data: Cow::Borrowed(&silence),
                    sample_rate: conn.sample_rate,
                    num_channels: conn.num_channels,
                    samples_per_channel: frame_samples_per_ch as u32,
                };
                for _ in 0..silence_tail_frames {
                    let _ = conn.source.capture_frame(&frame).await;
                }
            }

            let was_stopped = stopped.load(Ordering::SeqCst) || conn.is_closed();
            let mut exit_status = None;
            if let Some(mut c) = child.take() {
                if was_stopped {
                    let _ = c.kill().await;
                    let _ = c.wait().await;
                } else {
                    match tokio::time::timeout(Duration::from_millis(500), c.wait()).await {
                        Ok(Ok(st)) => exit_status = Some(st),
                        _ => {
                            let _ = c.kill().await;
                            let _ = c.wait().await;
                        }
                    }
                }
            }

            if !was_stopped {
                if let Some(task) = stderr_task {
                    if let Ok(Ok(err_txt)) =
                        tokio::time::timeout(Duration::from_millis(250), task).await
                    {
                        let failed_status = exit_status.is_some_and(|st| !st.success());
                        let total_played = played_ms.load(Ordering::Relaxed);
                        if !err_txt.is_empty() && (failed_status || total_played == 0) {
                            warn!(
                                guild_id = conn.guild_id,
                                channel_id = conn.channel_id,
                                played_ms = total_played,
                                stderr = %err_txt,
                                "FFmpeg hata çıktısı"
                            );
                            if final_res.is_ok() {
                                final_res = Err(format!("FFmpeg hatası: {err_txt}"));
                            }
                        }
                    }
                }
            } else if let Some(task) = stderr_task {
                task.abort();
            }

            let _ = done_tx.send(Some(final_res));
        });

        handle
    }

    /// Ses kanalından temiz şekilde ayrılır: aktif sesi durdurur, LiveKit odasını kapatır ve Gateway'e ayrılma paketi yollar.
    pub async fn leave(&self) -> Result<(), MicupError> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }

        self.stop_playback().await;

        let active_room = self
            .migrated_room
            .lock()
            .await
            .as_ref()
            .map(|(_, r)| Arc::clone(r))
            .unwrap_or_else(|| Arc::clone(&self.room));
        if let Some(sid) = self.publication_sid.lock().await.take() {
            let _ = active_room.local_participant().unpublish_track(&sid).await;
        }
        let _ = active_room.close().await;
        if !Arc::ptr_eq(&active_room, &self.room) {
            let _ = self.room.close().await;
        }

        if let Some(task) = self.event_task.lock().await.take() {
            task.abort();
        }

        let cid = self.connection_id();
        if let Some(ref sender) = self.shard_sender {
            let _ = sender.leave_voice_connection(self.guild_id, cid.as_deref());
        }

        if let Some(ref mgr) = self.manager_state {
            if let Ok(mut guard) = mgr.lock() {
                let key = VoiceSessionKey::new(self.guild_id, self.channel_id);
                guard.connections.remove(&key);
                guard.known_connections.remove(&key);
            }
        }

        info!(
            guild_id = self.guild_id,
            channel_id = self.channel_id,
            "Ses bağlantısı sonlandırıldı ve kanaldan ayrılındı"
        );
        Ok(())
    }

    /// Yalnızca yerel FFmpeg/LiveKit oturumunu kapatır; Gateway'e ayrılma paketi (`Opcode 4`) göndermez.
    /// Sıfır kesintili (zero-downtime) deploy/restart sırasında yeni konteynerin ses bağlantısını düşürmemek için kullanılır.
    pub async fn detach_local(&self) -> Result<(), MicupError> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }

        self.stop_playback().await;

        let active_room = self
            .migrated_room
            .lock()
            .await
            .as_ref()
            .map(|(_, r)| Arc::clone(r))
            .unwrap_or_else(|| Arc::clone(&self.room));
        if let Some(sid) = self.publication_sid.lock().await.take() {
            let _ = active_room.local_participant().unpublish_track(&sid).await;
        }
        let _ = active_room.close().await;
        if !Arc::ptr_eq(&active_room, &self.room) {
            let _ = self.room.close().await;
        }

        if let Some(task) = self.event_task.lock().await.take() {
            task.abort();
        }

        if let Some(ref mgr) = self.manager_state {
            if let Ok(mut guard) = mgr.lock() {
                let key = VoiceSessionKey::new(self.guild_id, self.channel_id);
                guard.connections.remove(&key);
                guard.known_connections.remove(&key);
            }
        }

        info!(
            guild_id = self.guild_id,
            channel_id = self.channel_id,
            "Yerel LiveKit ses oturumu Gateway ayrılması gönderilmeden kapatıldı (devir modu)"
        );
        Ok(())
    }
}

/// Tüm sunucu ve kanallardaki ses oturumlarını ve Gateway `op 4` / `VOICE_SERVER_UPDATE`
/// el sıkışmalarını yöneten merkezi yönetici.
pub struct VoiceManager {
    state: Arc<StdMutex<ManagerState>>,
    shard_sender: StdMutex<Option<ShardSender>>,
}

impl Default for VoiceManager {
    fn default() -> Self {
        Self::new()
    }
}

impl VoiceManager {
    pub fn new() -> Self {
        Self {
            state: Arc::new(StdMutex::new(ManagerState {
                bot_user_id: None,
                known_connections: HashMap::new(),
                pending_joins: Vec::new(),
                #[cfg(feature = "voice")]
                connections: HashMap::new(),
            })),
            shard_sender: StdMutex::new(None),
        }
    }

    pub fn with_shard_sender(self, sender: ShardSender) -> Self {
        self.set_shard_sender(sender);
        self
    }

    pub fn set_shard_sender(&self, sender: ShardSender) {
        if let Ok(mut g) = self.shard_sender.lock() {
            *g = Some(sender);
        }
    }

    pub fn set_bot_user_id(&self, user_id: u64) {
        if let Ok(mut g) = self.state.lock() {
            g.bot_user_id = Some(user_id);
        }
    }

    /// Gateway `READY` olayından bot kullanıcı kimliğini kaydeder.
    pub fn handle_ready(&self, ready: &ReadyEvent) {
        self.set_bot_user_id(ready.user.id.get());
    }

    /// Gateway `VOICE_STATE_UPDATE` olayını işler (`connection_id` öğrenir ve kopmaları temizler).
    pub fn handle_voice_state(&self, vs: &VoiceState) {
        let Ok(mut g) = self.state.lock() else {
            return;
        };
        let is_self = g
            .bot_user_id
            .map(|id| id == vs.user_id.get())
            .unwrap_or(false);
        if !is_self {
            return;
        }

        let Some(guild_id) = vs.guild_id.map(|id| id.get()) else {
            return;
        };

        if let Some(ch_id) = vs.channel_id.map(|id| id.get()) {
            let key = VoiceSessionKey::new(guild_id, ch_id);
            if let Some(ref cid) = vs.connection_id {
                if !cid.is_empty() {
                    g.known_connections.insert(key, cid.clone());
                    #[cfg(feature = "voice")]
                    if let Some(conn) = g.connections.get(&key) {
                        if let Ok(mut c) = conn.connection_id.lock() {
                            *c = Some(cid.clone());
                        }
                    }
                }
            }
        } else if let Some(ref cid) = vs.connection_id {
            g.known_connections.retain(|_, v| v != cid);
        } else {
            g.known_connections.retain(|k, _| k.guild_id != guild_id);
        }
    }

    /// Gateway `VOICE_SERVER_UPDATE` olayını bekleyen katılma taleplerine iletir.
    pub fn handle_voice_server(&self, vsu: &VoiceServerUpdate) {
        let Ok(mut g) = self.state.lock() else {
            return;
        };
        let mut idx = 0;
        while idx < g.pending_joins.len() {
            let pending = &g.pending_joins[idx];
            let channel_match =
                vsu.channel_id.get() != 0 && pending.channel_id == vsu.channel_id.get();
            let guild_and_jwt_match = vsu.guild_id.map(|id| id.get()) == Some(pending.guild_id)
                && jwt_room_matches(vsu.token(), pending.guild_id, pending.channel_id);
            let known_cid_match = !vsu.connection_id.is_empty()
                && g.known_connections
                    .get(&VoiceSessionKey::new(pending.guild_id, pending.channel_id))
                    .is_some_and(|cid| cid == &vsu.connection_id);

            if channel_match || guild_and_jwt_match || known_cid_match {
                let item = g.pending_joins.remove(idx);
                let _ = item.tx.send(Ok(vsu.clone()));
                return;
            }
            idx += 1;
        }

        // Bekleyen yeni katılım yoksa, aktif bir ses oturumu için sunucu taşınması / yeniden bağlanma kontrol et
        #[cfg(feature = "voice")]
        {
            let new_ep = normalize_livekit_url(vsu.endpoint());
            if new_ep.is_empty() || vsu.token().trim().is_empty() {
                return;
            }
            let target_conn = g.connections.iter().find_map(|(k, c)| {
                if c.is_closed() {
                    return None;
                }
                let ch_match = vsu.channel_id.get() != 0 && k.channel_id == vsu.channel_id.get();
                let guild_jwt_match = vsu.guild_id.map(|id| id.get()) == Some(k.guild_id)
                    && jwt_room_matches(vsu.token(), k.guild_id, k.channel_id);
                let cid_match = !vsu.connection_id.is_empty()
                    && c.connection_id().as_deref() == Some(vsu.connection_id.as_str());
                if ch_match || guild_jwt_match || cid_match {
                    Some(Arc::clone(c))
                } else {
                    None
                }
            });
            drop(g);

            if let Some(conn) = target_conn {
                let vsu_owned = vsu.clone();
                tokio::spawn(async move {
                    let cur_ep = conn
                        .migrated_room
                        .lock()
                        .await
                        .as_ref()
                        .map(|(ep, _)| ep.clone())
                        .unwrap_or_else(|| conn.endpoint.clone());
                    let cur_state = conn
                        .migrated_room
                        .lock()
                        .await
                        .as_ref()
                        .map(|(_, r)| r.connection_state())
                        .unwrap_or_else(|| conn.room.connection_state());
                    if cur_ep != new_ep || cur_state == ConnectionState::Disconnected {
                        if let Err(err) = conn.migrate_to_server_update(&vsu_owned).await {
                            warn!(
                                guild_id = conn.guild_id,
                                channel_id = conn.channel_id,
                                error = %err,
                                "VOICE_SERVER_UPDATE otomatik ses kurtarma başarısız"
                            );
                        }
                    }
                });
            }
        }
    }

    /// Gateway `GATEWAY_ERROR` (`op 12`) olayını bekleyen ses katılımlarına hızlıca hata olarak iletir.
    pub fn handle_gateway_error(&self, err: &GatewayErrorEvent) {
        let Ok(mut g) = self.state.lock() else {
            return;
        };
        let mut idx = 0;
        while idx < g.pending_joins.len() {
            let pending = &g.pending_joins[idx];
            let same_channel = err
                .channel_id
                .map(|c| c.get() == pending.channel_id)
                .unwrap_or(false);
            let same_guild = err
                .guild_id
                .map(|gid| gid.get() == pending.guild_id)
                .unwrap_or(false);
            if same_channel || (same_guild && err.channel_id.is_none()) {
                let item = g.pending_joins.remove(idx);
                let _ = item
                    .tx
                    .send(Err(MicupError::Voice(format!("{}: {}", err.code, err.message))));
            } else {
                idx += 1;
            }
        }
    }

    /// Belirtilen sunucu/kanal için kayıtlı `connection_id` değerini döndürür.
    pub fn known_connection_id(&self, guild_id: u64, channel_id: u64) -> Option<String> {
        self.state
            .lock()
            .ok()
            .and_then(|g| {
                g.known_connections
                    .get(&VoiceSessionKey::new(guild_id, channel_id))
                    .cloned()
            })
    }
}

#[cfg(feature = "voice")]
impl VoiceManager {
    /// Mevcut aktif bağlantıyı döndürür (eğer açık ve bağlıysa).
    pub fn get_connection(&self, guild_id: u64, channel_id: u64) -> Option<Arc<VoiceConnection>> {
        let g = self.state.lock().ok()?;
        let conn = g
            .connections
            .get(&VoiceSessionKey::new(guild_id, channel_id))?
            .clone();
        if conn.is_closed() {
            None
        } else {
            Some(conn)
        }
    }

    /// Aynı sunucudaki ilk aktif bağlantıyı döndürür.
    pub fn get_guild_connection(&self, guild_id: u64) -> Option<Arc<VoiceConnection>> {
        let g = self.state.lock().ok()?;
        g.connections
            .iter()
            .find(|(k, c)| k.guild_id == guild_id && !c.is_closed())
            .map(|(_, c)| Arc::clone(c))
    }

    /// Belirtilen ses kanalına Gateway `op 4` gönderir, `VOICE_SERVER_UPDATE` bekler
    /// ve LiveKit odasına tam audio yayınıyla bağlanır.
    pub async fn join_channel(
        &self,
        guild_id: u64,
        channel_id: u64,
        options: VoiceJoinOptions,
    ) -> Result<Arc<VoiceConnection>, MicupError> {
        if let Some(existing) = self.get_connection(guild_id, channel_id) {
            return Ok(existing);
        }

        let sender = self
            .shard_sender
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| {
                MicupError::Gateway(
                    "VoiceManager içinde ShardSender tanımlı değil; Gateway komutu gönderilemedi"
                        .to_string(),
                )
            })?;

        let (tx, rx) = oneshot::channel();
        {
            let mut g = self
                .state
                .lock()
                .map_err(|_| MicupError::Voice("VoiceManager state kilidi bozuldu".to_string()))?;
            g.pending_joins.push(PendingJoin {
                guild_id,
                channel_id,
                tx,
            });
        }

        // Yeni ses oturumu başlatırken Micup protokolüne uygun olarak connection_id göndermiyoruz.
        sender.send_voice_state(GatewayVoiceState {
            guild_id: Id(guild_id),
            channel_id: Some(Id(channel_id)),
            self_mute: options.self_mute,
            self_deaf: options.self_deaf,
            self_video: options.self_video,
            connection_id: None,
            self_stream: options.self_stream,
        })?;

        let vsu = match tokio::time::timeout(options.timeout, rx).await {
            Ok(Ok(Ok(vsu))) => vsu,
            Ok(Ok(Err(e))) => return Err(e),
            Ok(Err(_)) => {
                return Err(MicupError::Voice(
                    "VOICE_SERVER_UPDATE kanalı beklenmedik şekilde kapandı".to_string(),
                ))
            }
            Err(_) => {
                if let Ok(mut g) = self.state.lock() {
                    g.pending_joins
                        .retain(|p| !(p.guild_id == guild_id && p.channel_id == channel_id));
                }
                return Err(MicupError::Voice(format!(
                    "VOICE_SERVER_UPDATE zaman aşımına uğradı ({} sn)",
                    options.timeout.as_secs()
                )));
            }
        };

        self.connect_with_server_update(vsu, options).await
    }

    /// Halihazırda alınmış bir `VOICE_SERVER_UPDATE` üzerinden doğrudan LiveKit bağlantısı kurar.
    pub async fn connect_with_server_update(
        &self,
        mut vsu: VoiceServerUpdate,
        options: VoiceJoinOptions,
    ) -> Result<Arc<VoiceConnection>, MicupError> {
        let sender = self.shard_sender.lock().ok().and_then(|g| g.clone());
        let guild_id = vsu.guild_id.map(|g| g.get()).unwrap_or(0);
        let channel_id = vsu.channel_id.get();

        if vsu.connection_id.is_empty() {
            if let Some(cid) = self.known_connection_id(guild_id, channel_id) {
                vsu.connection_id = cid;
            }
        }

        let mut conn = VoiceConnection::connect_from_server_update(&vsu, options, sender).await?;
        if let Some(inner) = Arc::get_mut(&mut conn) {
            inner.manager_state = Some(Arc::clone(&self.state));
        }

        if let Ok(mut g) = self.state.lock() {
            let key = VoiceSessionKey::new(guild_id, channel_id);
            if let Some(cid) = conn.connection_id() {
                g.known_connections.insert(key, cid);
            }
            g.connections.insert(key, Arc::clone(&conn));
        }

        Ok(conn)
    }

    /// Belirtilen ses kanalındaki aktif bağlantıyı sonlandırır.
    pub async fn leave_channel(&self, guild_id: u64, channel_id: u64) -> Result<(), MicupError> {
        if let Some(conn) = self.get_connection(guild_id, channel_id) {
            return conn.leave().await;
        }
        let cid = self.known_connection_id(guild_id, channel_id);
        if let Some(sender) = self.shard_sender.lock().ok().and_then(|g| g.clone()) {
            sender.leave_voice_connection(guild_id, cid.as_deref())?;
        }
        Ok(())
    }

    /// Belirtilen sunucudaki tüm ses bağlantılarından ayrılır.
    pub async fn leave_guild(&self, guild_id: u64) -> Result<(), MicupError> {
        let conns: Vec<Arc<VoiceConnection>> = {
            let g = self
                .state
                .lock()
                .map_err(|_| MicupError::Voice("VoiceManager kilidi bozuldu".to_string()))?;
            g.connections
                .iter()
                .filter(|(k, _)| k.guild_id == guild_id)
                .map(|(_, c)| Arc::clone(c))
                .collect()
        };
        for c in conns {
            let _ = c.leave().await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_normalize_livekit_url() {
        assert_eq!(
            normalize_livekit_url("https://livekit.micup.gg"),
            "wss://livekit.micup.gg"
        );
        assert_eq!(
            normalize_livekit_url("http://localhost:7880"),
            "ws://localhost:7880"
        );
        assert_eq!(
            normalize_livekit_url("wss://sfu.micup.gg"),
            "wss://sfu.micup.gg"
        );
        assert_eq!(normalize_livekit_url("sfu.micup.gg"), "wss://sfu.micup.gg");
    }

    #[test]
    fn test_jwt_room_parsing_and_matching() {
        let payload = serde_json::json!({
            "sub": "user_1_c1",
            "video": {
                "roomJoin": true,
                "room": "guild_1567_channel_8899"
            }
        });
        let b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(payload.to_string().as_bytes());
        let jwt = format!("eyJhbGciOiJIUzI1NiJ9.{b64}.sig");

        assert_eq!(
            parse_jwt_room_claim(&jwt).as_deref(),
            Some("guild_1567_channel_8899")
        );
        assert!(jwt_room_matches(&jwt, 1567, 8899));
        assert!(!jwt_room_matches(&jwt, 1567, 9999));
    }

    #[test]
    fn test_scale_pcm_and_queue_rounding() {
        assert_eq!(normalize_queue_size_ms(0), 0);
        assert_eq!(normalize_queue_size_ms(1), 10);
        assert_eq!(normalize_queue_size_ms(200), 200);
        assert_eq!(normalize_queue_size_ms(255), 260);

        let mut out = Vec::new();
        scale_pcm_i16(&[10_000, -10_000, 30_000], 0.5, 1.0, &mut out);
        assert_eq!(out, vec![5_000, -5_000, 15_000]);

        scale_pcm_i16(&[30_000, -30_000], 2.0, 1.0, &mut out);
        assert_eq!(out, vec![i16::MAX, i16::MIN]);
    }

    #[test]
    fn test_voice_manager_pending_server_update_correlation() {
        let mgr = VoiceManager::new();
        mgr.set_bot_user_id(999);

        mgr.handle_voice_state(&VoiceState {
            guild_id: Some(Id(10)),
            channel_id: Some(Id(20)),
            user_id: Id(999),
            connection_id: Some("conn_alpha".to_string()),
            ..Default::default()
        });
        assert_eq!(
            mgr.known_connection_id(10, 20).as_deref(),
            Some("conn_alpha")
        );

        let (tx, mut rx) = oneshot::channel();
        {
            let mut g = mgr.state.lock().unwrap();
            g.pending_joins.push(PendingJoin {
                guild_id: 10,
                channel_id: 20,
                tx,
            });
        }

        mgr.handle_voice_server(&VoiceServerUpdate {
            token: "jwt_tok".to_string(),
            endpoint: "https://lk.micup.gg".to_string(),
            connection_id: "conn_alpha".to_string(),
            channel_id: Id(20),
            guild_id: Some(Id(10)),
            ..Default::default()
        });

        let vsu = rx.try_recv().unwrap().unwrap();
        assert_eq!(vsu.normalized_wss_endpoint(), "wss://lk.micup.gg");
    }

    #[test]
    fn test_voice_manager_gateway_error_fast_fail() {
        let mgr = VoiceManager::new();
        let (tx, mut rx) = oneshot::channel();
        {
            let mut g = mgr.state.lock().unwrap();
            g.pending_joins.push(PendingJoin {
                guild_id: 100,
                channel_id: 200,
                tx,
            });
        }

        mgr.handle_gateway_error(&GatewayErrorEvent {
            code: "VOICE_PERMISSION_DENIED".to_string(),
            message: "Bağlanma izni yok".to_string(),
            guild_id: Some(Id(100)),
            channel_id: Some(Id(200)),
            connection_id: None,
        });

        let err = rx
            .try_recv()
            .expect("PendingJoin hata almalıydı")
            .unwrap_err();
        match err {
            MicupError::Voice(msg) => assert!(msg.contains("VOICE_PERMISSION_DENIED")),
            other => panic!("Beklenen MicupError::Voice, alınan: {:?}", other),
        }
    }

    #[test]
    fn test_voice_join_options_and_playback_handle_controls() {
        let music = VoiceJoinOptions::music();
        assert!(!music.self_mute);
        assert!(music.self_deaf);
        assert!(!music.self_video);
        assert!((music.headroom - DEFAULT_HEADROOM).abs() < f32::EPSILON);

        let conv = VoiceJoinOptions::conversational()
            .self_video(true)
            .headroom(0.75)
            .queue_size_ms(240)
            .timeout(Duration::from_secs(30));
        assert!(!conv.self_deaf);
        assert!(conv.self_video);
        assert_eq!(conv.queue_size_ms, 240);
        assert_eq!(conv.timeout, Duration::from_secs(30));

        let paused = Arc::new(AtomicBool::new(false));
        let stopped = Arc::new(AtomicBool::new(false));
        let volume_bits = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let played_ms = Arc::new(AtomicU64::new(400));
        let notify = Arc::new(Notify::new());
        let (_done_tx, done_rx) = tokio::sync::watch::channel(None);

        let handle = PlaybackHandle {
            paused,
            stopped,
            volume_bits,
            played_ms,
            notify,
            done_rx,
        };

        assert!(!handle.is_paused());
        assert!(!handle.is_stopped());
        assert_eq!(handle.played_ms(), 400);

        handle.pause();
        assert!(handle.is_paused());
        handle.resume();
        assert!(!handle.is_paused());

        handle.set_volume(0.35);
        assert!((handle.volume() - 0.35).abs() < 1e-6);

        handle.stop();
        assert!(handle.is_stopped());
    }
}
