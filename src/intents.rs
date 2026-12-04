//! Micup Gateway Niyetleri (Intents).
//!
//! Bit hesaplamalarıyla uğraşmadan hazır niyet kombinasyonları sunar.

use std::ops::{BitOr, BitOrAssign};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Intents(pub u64);

impl Intents {
    pub const GUILDS: u64 = 1 << 0;
    pub const GUILD_MEMBERS: u64 = 1 << 1;
    pub const GUILD_MODERATION: u64 = 1 << 2;
    pub const GUILD_EMOJIS_AND_STICKERS: u64 = 1 << 3;
    pub const GUILD_INTEGRATIONS: u64 = 1 << 4;
    pub const GUILD_WEBHOOKS: u64 = 1 << 5;
    pub const GUILD_INVITES: u64 = 1 << 6;
    pub const GUILD_VOICE_STATES: u64 = 1 << 7;
    pub const GUILD_PRESENCES: u64 = 1 << 8;
    pub const GUILD_MESSAGES: u64 = 1 << 9;
    pub const GUILD_MESSAGE_REACTIONS: u64 = 1 << 10;
    pub const GUILD_MESSAGE_TYPING: u64 = 1 << 11;
    pub const DIRECT_MESSAGES: u64 = 1 << 12;
    pub const DIRECT_MESSAGE_REACTIONS: u64 = 1 << 13;
    pub const DIRECT_MESSAGE_TYPING: u64 = 1 << 14;
    pub const MESSAGE_CONTENT: u64 = 1 << 15;
    pub const GUILD_SCHEDULED_EVENTS: u64 = 1 << 16;
    pub const AUTO_MODERATION_CONFIGURATION: u64 = 1 << 20;
    pub const AUTO_MODERATION_EXECUTION: u64 = 1 << 21;
    pub const GUILD_MESSAGE_POLLS: u64 = 1 << 24;
    pub const DIRECT_MESSAGE_POLLS: u64 = 1 << 25;

    /// Ayrıcalıklı (privileged) intent bitleri: `GUILD_MEMBERS | GUILD_PRESENCES | MESSAGE_CONTENT`.
    pub const PRIVILEGED: u64 =
        Self::GUILD_MEMBERS | Self::GUILD_PRESENCES | Self::MESSAGE_CONTENT;

    pub const fn new(bits: u64) -> Self {
        Self(bits)
    }

    /// Çoğu bot için yeterli olan standart niyetler (`GUILDS | GUILD_MESSAGES | MESSAGE_CONTENT`).
    pub const fn default_intents() -> Self {
        Self(Self::GUILDS | Self::GUILD_MESSAGES | Self::MESSAGE_CONTENT)
    }

    /// Ayrıcalıklı intent'ler olmadan temel niyetler (`GUILDS | GUILD_MESSAGES`).
    pub const fn non_privileged_default() -> Self {
        Self(Self::GUILDS | Self::GUILD_MESSAGES)
    }

    /// Tüm ayrıcalıklı bitleri (`GUILD_MEMBERS | GUILD_PRESENCES | MESSAGE_CONTENT`) maskeden çıkarır.
    pub const fn without_privileged(self) -> Self {
        Self(self.0 & !Self::PRIVILEGED)
    }

    /// Ayrıcalıklı bir intent içerip içermediğini kontrol eder.
    pub const fn has_privileged(self) -> bool {
        (self.0 & Self::PRIVILEGED) != 0
    }

    /// Tüm standart niyetleri etkinleştirir.
    pub const fn all() -> Self {
        Self(
            Self::GUILDS
                | Self::GUILD_MEMBERS
                | Self::GUILD_MODERATION
                | Self::GUILD_EMOJIS_AND_STICKERS
                | Self::GUILD_INTEGRATIONS
                | Self::GUILD_WEBHOOKS
                | Self::GUILD_INVITES
                | Self::GUILD_VOICE_STATES
                | Self::GUILD_PRESENCES
                | Self::GUILD_MESSAGES
                | Self::GUILD_MESSAGE_REACTIONS
                | Self::GUILD_MESSAGE_TYPING
                | Self::DIRECT_MESSAGES
                | Self::DIRECT_MESSAGE_REACTIONS
                | Self::DIRECT_MESSAGE_TYPING
                | Self::MESSAGE_CONTENT
                | Self::GUILD_SCHEDULED_EVENTS
                | Self::AUTO_MODERATION_CONFIGURATION
                | Self::AUTO_MODERATION_EXECUTION
                | Self::GUILD_MESSAGE_POLLS
                | Self::DIRECT_MESSAGE_POLLS,
        )
    }

    pub const fn bits(self) -> u64 {
        self.0
    }
}

/// Micup / Fluxer Gateway `IDENTIFY` paketinde `d.flags` olarak gönderilen oturum bayrakları.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct GatewayIdentifyFlags(pub u64);

impl GatewayIdentifyFlags {
    pub const DEBOUNCE_MESSAGE_REACTIONS: u64 = 1 << 1;
    pub const CHANNEL_THREADS: u64 = 1 << 2;
    pub const GUILD_VISITS: u64 = 1 << 3;
    /// Gateway reddedilen ses katılımlarında `GATEWAY_ERROR` (`op: 12`) döner.
    pub const VOICE_JOIN_ERRORS: u64 = 1 << 16;
    /// Gateway sonlandırılan ses oturumlarında `disconnect_reason` bildirir.
    pub const VOICE_REMOVAL_REASONS: u64 = 1 << 17;

    pub const fn new(bits: u64) -> Self {
        Self(bits)
    }

    pub const fn voice_defaults() -> Self {
        Self(Self::VOICE_JOIN_ERRORS | Self::VOICE_REMOVAL_REASONS)
    }

    pub const fn bits(self) -> u64 {
        self.0
    }
}

impl BitOr for Intents {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self::Output {
        Self(self.0 | rhs.0)
    }
}

impl BitOr<u64> for Intents {
    type Output = Self;
    fn bitor(self, rhs: u64) -> Self::Output {
        Self(self.0 | rhs)
    }
}

impl BitOrAssign<u64> for Intents {
    fn bitor_assign(&mut self, rhs: u64) {
        self.0 |= rhs;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_intents_privileged_and_defaults() {
        let all_default = Intents::default_intents();
        assert!(all_default.has_privileged());

        let non_priv = Intents::non_privileged_default();
        assert!(!non_priv.has_privileged());
        assert_eq!(all_default.without_privileged().bits(), non_priv.bits());

        let custom = Intents::new(
            Intents::GUILDS
                | Intents::GUILD_MEMBERS
                | Intents::GUILD_MESSAGE_POLLS
                | Intents::DIRECT_MESSAGE_POLLS,
        );
        assert!(custom.has_privileged());
        let stripped = custom.without_privileged();
        assert!(!stripped.has_privileged());
        assert_eq!(
            stripped.bits(),
            Intents::GUILDS | Intents::GUILD_MESSAGE_POLLS | Intents::DIRECT_MESSAGE_POLLS
        );
    }

    #[test]
    fn test_gateway_identify_flags() {
        let flags = GatewayIdentifyFlags::voice_defaults();
        assert_ne!(flags.bits() & GatewayIdentifyFlags::VOICE_JOIN_ERRORS, 0);
        assert_ne!(
            flags.bits() & GatewayIdentifyFlags::VOICE_REMOVAL_REASONS,
            0
        );
    }
}
