//! System channel (`CHANNEL_SYSTEM = 0x0F`) binary messages.
//!
//! Wire envelope on RNLink `Business::System (0x0F)`:
//! ```text
//! [version: u8 = 0x01][msg_tag: u8][payload...]
//! ```
//!
//! Message tags:
//! - `0x01`: [`ClockSync`] (Phone -> Glasses, 10 bytes total)
//! - `0x02`: [`PhoneState`] (Phone -> Glasses, 6 bytes total)
//! - `0x03`: [`SettingsSync`] (Phone <-> Glasses, 9–12 bytes; optional debug/caption/translation fields)
//! - `0x04`: [`HandoffCmd`] (Phone -> Glasses, 3 bytes total)
//! - `0x05`: [`GlassesStatus`] (Glasses -> Phone, 10 bytes total)
//! - `0x06`: explicit settings read, answered with [`SettingsSync`]
//! - `0x0C` (Phone <-> Glasses): when alerts show ([`crate::alerts`])
//! - `0x07`: [`OwnSettings`] (Phone <-> Glasses, 12 bytes; 9 in the first revision): the settings the glasses keep
//!   themselves. Every one from the phone is answered with all of them as they then stand
//! - `0x08`: [`TimeSync`] (Phone -> Glasses, 16 bytes): UTC and the time zone. Sent just
//!   before [`ClockSync`], which older firmware goes by and which then says nothing new
//! - `0x09`: alarms, both ways ([`crate::alarms`])

use crate::PROTOCOL_VERSION;
use crate::alarms::{AlarmsMessage, TAG_ALARMS};
use crate::time::Zone;
use crate::alerts::{AlertRulesMessage, TAG_ALERT_RULES};
use crate::wire::{ProtoError, Reader, Writer};

/// RNLink business channel ID for system messages (`Business::System`).
pub const CHANNEL_SYSTEM: u8 = 0x0F;

/// Leading protocol magic / version byte on `CHANNEL_SYSTEM`.
pub const SYSTEM_PROTO_VERSION: u8 = PROTOCOL_VERSION;

/// `SystemMessage` wire tags.
pub const TAG_CLOCK_SYNC: u8 = 0x01;
pub const TAG_PHONE_STATE: u8 = 0x02;
pub const TAG_SETTINGS_SYNC: u8 = 0x03;
pub const TAG_HANDOFF_CMD: u8 = 0x04;
pub const TAG_GLASSES_STATUS: u8 = 0x05;
pub const TAG_SETTINGS_READ: u8 = 0x06;
pub const TAG_OWN_SETTINGS: u8 = 0x07;
pub const TAG_TIME_SYNC: u8 = 0x08;

/// What the third byte of [`OwnSettings`] says: which settings there are. A later one adds its
/// own after these and raises this; these stay where they are.
pub const OWN_SETTINGS_REVISION: u8 = 2;

/// In [`OwnSettings`], a setting that is left as it is.
const LEAVE: u8 = 0xFF;

/// Wall-clock time synchronization from Phone to Glasses (`tag = 0x01`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClockSync {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// The phone's time in UTC, and its time zone (`tag = 0x08`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeSync {
    pub utc: u32,
    /// Thousandths of the second that `utc` is in.
    pub ms: u16,
    pub zone: Zone,
}

/// Companion phone power / screen / link status (`tag = 0x02`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhoneState {
    pub battery_pct: u8,
    pub charging: bool,
    pub screen_on: bool,
    pub rssi_dbm: i8,
}

/// Head-gesture wake mode configured in companion settings.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WakeMode {
    Off = 0,
    HeadUp = 1,
    HeadDown = 2,
}

impl WakeMode {
    #[inline]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Result<Self, ProtoError> {
        match v {
            0 => Ok(Self::Off),
            1 => Ok(Self::HeadUp),
            2 => Ok(Self::HeadDown),
            _ => Err(ProtoError::InvalidTag),
        }
    }
}

/// Glasses display / UX / gesture settings synchronized between Phone and Glasses (`tag = 0x03`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingsSync {
    pub wake_mode: WakeMode,
    pub distance_preset: u8,
    pub brightness: u8,
    pub parallax_pct: u8,
    pub light_home: bool,
    pub tap_sensitivity: u8,
    pub wake_angle_deg: u8,
    /// Optional top-left real-time FPS / GPU / Atlas / IMU debug overlay toggle (wire byte 10).
    pub debug_hud: bool,
    /// Clean-room live captions toggle (wire byte 11; defaults to enabled for legacy peers).
    pub captions_enabled: bool,
    /// Clean-room live translation toggle (wire byte 12; defaults to enabled for legacy peers).
    pub translation_enabled: bool,
    /// Top panel row of the picture, `0..=60` (wire byte 13; a peer that leaves it out gets 60,
    /// the position this firmware has always used).
    pub picture_row: u8,
    /// The brightness holds whatever the light: "Automatic brightness" is off in Lens (wire byte 14;
    /// a peer that leaves it out has the level follow the light).
    pub brightness_fixed: bool,
}

/// The settings that are kept on the glasses, where the wearer changes them too (`tag = 0x07`).
/// From the phone: those to change, `None` for the rest (all `None` only asks). From the
/// glasses: every one as it stands. They are apart from [`SettingsSync`] because the phone
/// writes that whole record back at each connection, and these must not be written over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OwnSettings {
    pub look_around: Option<bool>,
    /// "Motion": true is Full, false Reduced.
    pub motion_full: Option<bool>,
    /// "Crown": 0 Light, 1 Medium, 2 Firm.
    pub crown_level: Option<u8>,
    pub hold_to_open: Option<bool>,
    pub extra_memory: Option<bool>,
    /// From the glasses: how the extra memory stands (`io_local_hal::psram_keep::Keep::note`).
    pub extra_memory_note: u8,
    /// How the two eyes' pictures are lined up; not there in the first revision.
    pub eyes: Option<EyeFit>,
}

/// How this wearer's two pictures are lined up, on top of what the distance asks for. All zero,
/// as it comes, is the picture as it always was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EyeFit {
    /// Rows the left and the right eye's picture is moved down (up when below zero).
    pub left: i8,
    pub right: i8,
    /// How far the two are moved together sideways (apart when below zero), in steps of two pixels.
    pub closer: i8,
}

impl EyeFit {
    /// The most of each, either way.
    pub const MOST: i8 = 8;
    /// Bytes when saved: a version, then the three, each counted from the least.
    pub const BYTES: usize = 4;
    const VERSION: u8 = 1;

    /// From the three, each counted from the least: 0 to 16. As on the link.
    fn from_counted(bytes: [u8; 3]) -> Option<Self> {
        if bytes.iter().any(|byte| *byte > Self::MOST as u8 * 2) {
            return None;
        }
        let value = |byte: u8| byte as i8 - Self::MOST;
        Some(Self { left: value(bytes[0]), right: value(bytes[1]), closer: value(bytes[2]) })
    }

    const fn counted(self) -> [u8; 3] {
        [(self.left + Self::MOST) as u8, (self.right + Self::MOST) as u8, (self.closer + Self::MOST) as u8]
    }

    /// Pixels to the right for the left and the right eye's picture. Both even: the display
    /// takes its rows from a whole byte on, which is two pixels.
    pub const fn sideways(self) -> (i16, i16) {
        let left = (self.closer as i16 + self.closer.signum() as i16) / 2 * 2;
        (left, left - self.closer as i16 * 2)
    }

    pub const fn to_bytes(self) -> [u8; Self::BYTES] {
        let [left, right, closer] = self.counted();
        [Self::VERSION, left, right, closer]
    }

    /// `None` if it is not one, or holds what no wearer can have chosen.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let &[Self::VERSION, left, right, closer] = bytes else { return None };
        Self::from_counted([left, right, closer])
    }
}

/// Cross-device continuity / handoff command from Phone to Glasses (`tag = 0x04`).
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffCmd {
    StartNav = 0,
    StartMusic = 1,
    // 2 opened the Reader. It is not to be used again.
    WakeHome = 3,
    PauseByPhoneWake = 4,
    StopProjection = 5,
}

impl HandoffCmd {
    #[inline]
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    #[inline]
    pub const fn from_u8(v: u8) -> Result<Self, ProtoError> {
        match v {
            0 => Ok(Self::StartNav),
            1 => Ok(Self::StartMusic),
            3 => Ok(Self::WakeHome),
            4 => Ok(Self::PauseByPhoneWake),
            5 => Ok(Self::StopProjection),
            _ => Err(ProtoError::InvalidTag),
        }
    }
}

/// Periodic live status report from Glasses to Phone (`tag = 0x05`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlassesStatus {
    pub screen_on: bool,
    pub active_app: u8,
    pub bat_left: u8,
    pub bat_right: u8,
    pub worn: bool,
    pub handoff_active: bool,
    pub fps_x10: u16,
}

/// Top-level message enum for [`CHANNEL_SYSTEM`] (`0x0F`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemMessage {
    ClockSync(ClockSync),
    TimeSync(TimeSync),
    Alarms(AlarmsMessage),
    PhoneState(PhoneState),
    SettingsSync(SettingsSync),
    /// Explicit settings read request (`tag = 0x06`), answered with the current [`SettingsSync`].
    SettingsRead,
    OwnSettings(OwnSettings),
    HandoffCmd(HandoffCmd),
    GlassesStatus(GlassesStatus),
    /// When alerts show, and how long a look lasts (`tag = 0x0C`).
    AlertRules(AlertRulesMessage),
}

impl SystemMessage {
    /// Encode this message into `out`, returning total bytes written.
    pub fn encode(&self, out: &mut [u8]) -> Result<usize, ProtoError> {
        let mut w = Writer::new(out);
        w.write_u8(SYSTEM_PROTO_VERSION)?;
        match self {
            Self::ClockSync(m) => {
                w.write_u8(TAG_CLOCK_SYNC)?;
                w.write_u16(m.year)?;
                w.write_u8(m.month)?;
                w.write_u8(m.day)?;
                w.write_u8(m.weekday)?;
                w.write_u8(m.hour)?;
                w.write_u8(m.minute)?;
                w.write_u8(m.second)?;
            }
            Self::TimeSync(m) => {
                w.write_u8(TAG_TIME_SYNC)?;
                w.write_u32(m.utc)?;
                w.write_u16(m.ms)?;
                w.write_i16(m.zone.offset_min)?;
                w.write_u32(m.zone.change_utc)?;
                w.write_i16(m.zone.after_min)?;
            }
            Self::Alarms(m) => m.encode(&mut w)?,
            Self::PhoneState(m) => {
                w.write_u8(TAG_PHONE_STATE)?;
                w.write_u8(m.battery_pct)?;
                w.write_bool(m.charging)?;
                w.write_bool(m.screen_on)?;
                w.write_i8(m.rssi_dbm)?;
            }
            Self::SettingsSync(m) => {
                w.write_u8(TAG_SETTINGS_SYNC)?;
                w.write_u8(m.wake_mode.to_u8())?;
                w.write_u8(m.distance_preset)?;
                w.write_u8(m.brightness)?;
                w.write_u8(m.parallax_pct)?;
                w.write_bool(m.light_home)?;
                w.write_u8(m.tap_sensitivity)?;
                w.write_u8(m.wake_angle_deg)?;
                w.write_bool(m.debug_hud)?;
                w.write_bool(m.captions_enabled)?;
                w.write_bool(m.translation_enabled)?;
                w.write_u8(m.picture_row)?;
                w.write_bool(m.brightness_fixed)?;
            }
            Self::SettingsRead => {
                w.write_u8(TAG_SETTINGS_READ)?;
            }
            Self::OwnSettings(m) => {
                w.write_u8(TAG_OWN_SETTINGS)?;
                w.write_u8(OWN_SETTINGS_REVISION)?;
                w.write_u8(m.look_around.map_or(LEAVE, u8::from))?;
                w.write_u8(m.motion_full.map_or(LEAVE, u8::from))?;
                w.write_u8(m.crown_level.unwrap_or(LEAVE))?;
                w.write_u8(m.hold_to_open.map_or(LEAVE, u8::from))?;
                w.write_u8(m.extra_memory.map_or(LEAVE, u8::from))?;
                w.write_u8(m.extra_memory_note)?;
                // Counted from the least, 0 to 16.
                let eyes = m.eyes.map_or([LEAVE; 3], EyeFit::counted);
                w.write_raw(&eyes)?;
            }
            Self::HandoffCmd(cmd) => {
                w.write_u8(TAG_HANDOFF_CMD)?;
                w.write_u8(cmd.to_u8())?;
            }
            Self::AlertRules(m) => {
                w.write_u8(TAG_ALERT_RULES)?;
                m.encode(&mut w)?;
            }
            Self::GlassesStatus(m) => {
                w.write_u8(TAG_GLASSES_STATUS)?;
                w.write_bool(m.screen_on)?;
                w.write_u8(m.active_app)?;
                w.write_u8(m.bat_left)?;
                w.write_u8(m.bat_right)?;
                w.write_bool(m.worn)?;
                w.write_bool(m.handoff_active)?;
                w.write_u16(m.fps_x10)?;
            }
        }
        Ok(w.pos())
    }

    /// Decode a [`SystemMessage`] from an RNLink `0x0F` payload slice.
    pub fn decode(buf: &[u8]) -> Result<Self, ProtoError> {
        let mut r = Reader::new(buf);
        let ver = r.read_u8()?;
        if ver != SYSTEM_PROTO_VERSION {
            return Err(ProtoError::UnsupportedVersion);
        }
        let tag = r.read_u8()?;
        match tag {
            TAG_CLOCK_SYNC => Ok(Self::ClockSync(ClockSync {
                year: r.read_u16()?,
                month: r.read_u8()?,
                day: r.read_u8()?,
                weekday: r.read_u8()?,
                hour: r.read_u8()?,
                minute: r.read_u8()?,
                second: r.read_u8()?,
            })),
            TAG_TIME_SYNC => {
                let (utc, ms) = (r.read_u32()?, r.read_u16()?);
                let zone = Zone { offset_min: r.read_i16()?, change_utc: r.read_u32()?, after_min: r.read_i16()? };
                // No zone is a whole day from UTC.
                if ms >= 1000 || zone.offset_min.unsigned_abs() >= 1440 || zone.after_min.unsigned_abs() >= 1440 {
                    return Err(ProtoError::InvalidTag);
                }
                Ok(Self::TimeSync(TimeSync { utc, ms, zone }))
            }
            TAG_ALARMS => Ok(Self::Alarms(AlarmsMessage::decode(&mut r)?)),
            TAG_PHONE_STATE => Ok(Self::PhoneState(PhoneState {
                battery_pct: r.read_u8()?,
                charging: r.read_bool()?,
                screen_on: r.read_bool()?,
                rssi_dbm: r.read_i8()?,
            })),
            TAG_SETTINGS_SYNC => {
                let wake_mode = WakeMode::from_u8(r.read_u8()?)?;
                let distance_preset = r.read_u8()?;
                let brightness = r.read_u8()?;
                let parallax_pct = r.read_u8()?;
                let light_home = r.read_bool()?;
                let tap_sensitivity = r.read_u8()?;
                let wake_angle_deg = r.read_u8()?;
                let debug_hud = match r.read_bool() {
                    Ok(v) => v,
                    Err(ProtoError::UnexpectedEof) => false,
                    Err(e) => return Err(e),
                };
                let captions_enabled = match r.read_bool() {
                    Ok(v) => v,
                    Err(ProtoError::UnexpectedEof) => true,
                    Err(e) => return Err(e),
                };
                let translation_enabled = match r.read_bool() {
                    Ok(v) => v,
                    Err(ProtoError::UnexpectedEof) => true,
                    Err(e) => return Err(e),
                };
                let picture_row = match r.read_u8() {
                    Ok(v) => v.min(60),
                    Err(ProtoError::UnexpectedEof) => 60,
                    Err(e) => return Err(e),
                };
                let brightness_fixed = match r.read_bool() {
                    Ok(v) => v,
                    Err(ProtoError::UnexpectedEof) => false,
                    Err(e) => return Err(e),
                };
                Ok(Self::SettingsSync(SettingsSync {
                    wake_mode,
                    distance_preset,
                    brightness,
                    parallax_pct,
                    light_home,
                    tap_sensitivity,
                    wake_angle_deg,
                    debug_hud,
                    captions_enabled,
                    translation_enabled,
                    picture_row,
                    brightness_fixed,
                }))
            }
            TAG_SETTINGS_READ => Ok(Self::SettingsRead),
            TAG_OWN_SETTINGS => {
                // A later revision only adds after these.
                let _revision = r.read_u8()?;
                let mut most = |top: u8| match r.read_u8()? {
                    LEAVE => Ok(None),
                    value if value <= top => Ok(Some(value)),
                    _ => Err(ProtoError::InvalidTag),
                };
                let mut own = OwnSettings {
                    look_around: most(1)?.map(|on| on != 0),
                    motion_full: most(1)?.map(|on| on != 0),
                    crown_level: most(2)?,
                    hold_to_open: most(1)?.map(|on| on != 0),
                    extra_memory: most(1)?.map(|on| on != 0),
                    extra_memory_note: r.read_u8()?,
                    eyes: None,
                };
                if r.remaining() > 0 {
                    let bytes = [r.read_u8()?, r.read_u8()?, r.read_u8()?];
                    if bytes != [LEAVE; 3] {
                        own.eyes = Some(EyeFit::from_counted(bytes).ok_or(ProtoError::InvalidTag)?);
                    }
                }
                Ok(Self::OwnSettings(own))
            }
            TAG_ALERT_RULES => Ok(Self::AlertRules(AlertRulesMessage::decode(&mut r)?)),
            TAG_HANDOFF_CMD => Ok(Self::HandoffCmd(HandoffCmd::from_u8(r.read_u8()?)?)),
            TAG_GLASSES_STATUS => Ok(Self::GlassesStatus(GlassesStatus {
                screen_on: r.read_bool()?,
                active_app: r.read_u8()?,
                bat_left: r.read_u8()?,
                bat_right: r.read_u8()?,
                worn: r.read_bool()?,
                handoff_active: r.read_bool()?,
                fps_x10: r.read_u16()?,
            })),
            _ => Err(ProtoError::InvalidTag),
        }
    }
}
