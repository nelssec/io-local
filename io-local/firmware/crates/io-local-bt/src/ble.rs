//! High-level BLE controller initialization, advertising, GATT host loop, and RNLink dispatch.
//!
//! Performs the BEST1700 HCI & BLE bring-up sequence:
//! 1. Optional real-silicon radio core bring-up (`radio::start_real_silicon_radio_with_blob`)
//!    when compiled with `has_bt_radio_blob` (or passed an explicit 625,364-byte blob)
//! 2. `HCI_RESET` (`0x0C03`)
//! 3. `HCI_READ_LOCAL_VERSION` (`0x1001`) — parses HCI/LMP version and manufacturer ID (`0x02D9` Bestechnic)
//! 4. `HCI_BES_CONTROLLER_AWAKE` (`0xFC77`) — vendor controller wake
//! 5. Buffer size query (`0x1005` / `0x2002`) — adapts outgoing L2CAP/ACL fragmentation size
//! 6. Event masks (`0x0C01` + `0x2001`) — enables LE Connection Complete & Disconnection events
//! 7. Address setup (`0xFC72` public + `0x2005` static random) from read-only factory NOR record
//!    (`0x30FF_C000` / `0x30FF_E000`) or virtual fallback `02:00:00:4E:52:01`
//! 8. BLE advertising (`0x2006` Adv Params, `0x2008` Adv Data with Flags + `0xB81D` + `"io-local"`,
//!    `0x2009` Scan Response, `0x200A` Adv Enable) — gracefully degrades to
//!    [`BtState::ControllerReady`] with `ble_advertising = false` against Renode's offline HCI stub.

use embassy_futures::select::{Either, select};
use crate::bulk;
use crate::gatt::L2CAP_CID_LE_SIGNALING;
use crate::link_speed::phy_name;
use embassy_time::{Duration, Instant, Timer};
use heapless::Deque;
#[cfg(not(all(test, not(target_arch = "arm"))))]
use io_local_hal::log_println;

#[cfg(all(test, not(target_arch = "arm")))]
macro_rules! log_println {
    () => {};
    ($($arg:tt)*) => {{
        let _ = core::format_args!($($arg)*);
    }};
}

use crate::gatt::{
    self, ATT_MAX_MTU, ATT_MIN_MTU, ATT_OP_HANDLE_VALUE_NTF, GattServer, HANDLE_RNLINK_NOTIFY_VAL,
    L2CAP_CID_ATT, L2CAP_CID_SMP, L2capReassembler, MAX_L2CAP_BUF,
};
use crate::hci::{
    BtError, BtTransport, H4Packet, H4PacketType, MAX_H4_PACKET_SIZE, count_completed_acl_packets,
};
use crate::link_service::{BleAppEvent, DiagProvider, LinkService, MAX_LINK_REPLY_BYTES};
use crate::ams::{Ams, Command, NowPlaying};
use crate::ancs::{self, Ancs};
use crate::radio::{self, RadioMode};
use crate::rnlink;
use crate::smp::{KeyReply, Smp};

// Standard & Vendor HCI Opcodes
pub const HCI_DISCONNECT: u16 = 0x0406;
pub const HCI_SET_EVENT_MASK: u16 = 0x0C01;
pub const HCI_RESET: u16 = 0x0C03;
pub const HCI_READ_LOCAL_VERSION: u16 = 0x1001;
pub const HCI_READ_BUFFER_SIZE: u16 = 0x1005;
pub const HCI_LE_SET_EVENT_MASK: u16 = 0x2001;
pub const HCI_LE_READ_BUFFER_SIZE: u16 = 0x2002;
pub const HCI_LE_READ_LOCAL_SUPPORTED_FEATURES: u16 = 0x2003;
pub const HCI_LE_SET_DATA_LENGTH: u16 = 0x2022;
pub const HCI_LE_READ_SUGGESTED_DEFAULT_DATA_LENGTH: u16 = 0x2023;
pub const HCI_LE_WRITE_SUGGESTED_DEFAULT_DATA_LENGTH: u16 = 0x2024;
pub const HCI_LE_READ_MAXIMUM_DATA_LENGTH: u16 = 0x202F;
pub const HCI_LE_READ_PHY: u16 = 0x2030;
pub const HCI_LE_SET_DEFAULT_PHY: u16 = 0x2031;
pub const HCI_LE_SET_PHY: u16 = 0x2032;
pub const HCI_LE_SET_RANDOM_ADDRESS: u16 = 0x2005;
pub const HCI_LE_SET_ADVERTISING_PARAMETERS: u16 = 0x2006;
pub const HCI_LE_SET_ADVERTISING_DATA: u16 = 0x2008;
pub const HCI_LE_SET_SCAN_RESPONSE_DATA: u16 = 0x2009;
pub const HCI_LE_SET_ADVERTISING_ENABLE: u16 = 0x200A;
pub const HCI_LE_RAND: u16 = 0x2018;
pub const HCI_LE_LONG_TERM_KEY_REQUEST_REPLY: u16 = 0x201A;
pub const HCI_LE_LONG_TERM_KEY_REQUEST_NEGATIVE_REPLY: u16 = 0x201B;
pub const HCI_LE_REMOTE_CONN_PARAM_REQ_REPLY: u16 = 0x2020;
pub const HCI_BES_SET_BD_ADDR: u16 = 0xFC72;
pub const HCI_BES_CONTROLLER_AWAKE: u16 = 0xFC77;

// Standard HCI Event Codes
pub const EVT_DISCONNECTION_COMPLETE: u8 = 0x05;
pub const EVT_ENCRYPTION_CHANGE: u8 = 0x08;
pub const EVT_COMMAND_COMPLETE: u8 = 0x0E;
pub const EVT_ENCRYPTION_KEY_REFRESH_COMPLETE: u8 = 0x30;
pub const LE_SUBEVT_LONG_TERM_KEY_REQUEST: u8 = 0x05;
pub const EVT_NUMBER_OF_COMPLETED_PACKETS: u8 = 0x13;
pub const EVT_LE_META: u8 = 0x3E;
pub const LE_SUBEVT_CONNECTION_COMPLETE: u8 = 0x01;
pub const LE_SUBEVT_CONNECTION_UPDATE_COMPLETE: u8 = 0x03;
pub const LE_SUBEVT_PHY_UPDATE_COMPLETE: u8 = 0x0C;
pub const LE_SUBEVT_REMOTE_CONN_PARAM_REQ: u8 = 0x06;
pub const LE_SUBEVT_DATA_LENGTH_CHANGE: u8 = 0x07;
pub const LE_SUBEVT_ENHANCED_CONNECTION_COMPLETE: u8 = 0x0A;
pub const LE_SUBEVT_ENHANCED_CONNECTION_COMPLETE_V2: u8 = 0x29;

// Standard HCI Status Codes
pub const HCI_STATUS_SUCCESS: u8 = 0x00;
pub const HCI_STATUS_UNKNOWN_COMMAND: u8 = 0x01;
pub const HCI_STATUS_COMMAND_DISALLOWED: u8 = 0x0C;
pub const HCI_STATUS_UNSUPPORTED_FEATURE: u8 = 0x11;

/// Bluetooth SIG Company Identifier for Bestechnic (Shanghai) Co., Ltd.
pub const MANUFACTURER_BESTECHNIC: u16 = 0x02D9;

/// Default BLE advertised device name for io-local.
pub const DEFAULT_DEVICE_NAME: &str = "io-local";

/// RNLink 16-bit BLE GATT service UUID advertised in `ADV_IND`.
pub const RNLINK_SERVICE_UUID_16: u16 = 0xB81D;

/// How long after encryption comes on the glasses wait before handing the phone its key.
#[cfg(target_os = "none")]
const KEY_HANDOVER_DELAY_MS: u64 = 400;

/// Milliseconds since the glasses started, for the log. Tests on a desktop have no clock.
fn uptime_ms() -> u64 {
    #[cfg(target_os = "none")]
    {
        Instant::now().as_millis()
    }
    #[cfg(not(target_os = "none"))]
    {
        #[cfg(test)]
        return TEST_MS.load(core::sync::atomic::Ordering::Relaxed);
        #[cfg(not(test))]
        0
    }
}

/// The time as the tests set it.
#[cfg(test)]
static TEST_MS: core::sync::atomic::AtomicU64 = core::sync::atomic::AtomicU64::new(0);

/// Virtual fallback MAC address in MSB-first display order (`02:00:00:4E:52:01`).
pub const VIRTUAL_MAC_DISPLAY: [u8; 6] = [0x02, 0x00, 0x00, 0x4E, 0x52, 0x01];

/// Virtual fallback MAC address in HCI little-endian wire order (`02:00:00:4E:52:01`).
pub const VIRTUAL_MAC_LE: [u8; 6] = [0x01, 0x52, 0x4E, 0x00, 0x00, 0x02];

const CMD_TIMEOUT: Duration = Duration::from_millis(1_000);
/// Bestechnic's "sleep setting" command: sleep allowed, woken from outside, slow-clock trim.
const HCI_VS_SLEEP_SETTING: u16 = 0xFC77;
const ACL_CREDIT_TIMEOUT: Duration = Duration::from_millis(1_000);
const DEFAULT_ACL_DATA_LEN: usize = 251;
const RE_ADV_MAX_ATTEMPTS: u8 = 3;
#[cfg_attr(test, allow(dead_code))]
const RE_ADV_RETRY_DELAY: Duration = Duration::from_millis(100);
/// How many times the controller is told to stay awake, and to answer, before it counts as gone.
const AWAKE_ATTEMPTS: u8 = 3;

// Making the link fast. Each of these is asked of the controller or the phone, never assumed:
// what comes back is logged, and a refusal leaves the link as it was.

/// The longest radio packet Bluetooth LE has, and the time one takes at the slowest speed that
/// is not long-range. Without asking, a controller sends 27 bytes a packet.
const LONG_PACKET_OCTETS: u16 = 251;
const LONG_PACKET_TIME_US: u16 = 2120;
/// Ask for the 2M radio speed once connected. The phone and the controller may each say no.
const PREFER_2M: bool = true;
/// The interval asked of the phone while a long transfer runs: 15 ms, the shortest an iPhone
/// gives an accessory (Apple's Accessory Design Guidelines: at least 15 ms, a multiple of 15 ms,
/// and the two ends either both 15 ms or 15 ms apart). Units of 1.25 ms.
const FAST_INTERVAL: (u16, u16) = (12, 12);
/// The interval asked for again once it is over: 30 to 45 ms. Stock asks for 30 ms while its
/// own link is in use and 120 ms after 30 s of silence.
const RELAXED_INTERVAL: (u16, u16) = (24, 36);
/// How many connection events the glasses may skip when they have nothing to send, asked for
/// with the relaxed interval once the link has been quiet: the radio then wakes about five
/// times a second in place of thirty. It only ever skips events it has nothing to say in: what
/// the glasses send goes at the next event as before, and what the phone sends waits at most
/// 45 ms x 5 = 225 ms for the first packet of an exchange. Inside Apple's rules for an
/// accessory: latency at most 30, interval x (latency + 1) at most 2 s, and three times that
/// under the supervision timeout (0.675 s against 6 s).
const REST_LATENCY: u16 = 4;
/// The same while the glasses rest folded, when that is asked for ([`BtController::set_long_rest`]):
/// the radio then wakes about once in 1.4 s, and what the phone sends waits that long at most.
/// Still inside Apple's rules: 45 ms x 31 = 1.4 s, three times that under the 6 s timeout.
const LONG_REST_LATENCY: u16 = 30;
/// How long after connecting, with no long transfer, the phone is asked for that.
const REST_AFTER_MS: u64 = 20_000;
/// The supervision timeout that goes with both, units of 10 ms: 6 s, the least Apple accepts.
const INTERVAL_TIMEOUT: u16 = 600;
/// How long after the last sign of a long transfer the fast interval is kept.
const BUSY_HOLD_MS: u64 = 30_000;
/// How many bulk notifications are sent before packets from the phone and dashboard traffic
/// are looked at again.
const BULK_BURST: usize = 4;
/// How long a command to the controller may go unanswered before the next is sent anyway.
const TUNE_ANSWER_MS: u64 = 2_000;

/// Things still to ask the controller about this connection, one at a time.
const TUNE_READ_PHY: u8 = 1 << 0;
const TUNE_DATA_LENGTH: u8 = 1 << 1;
const TUNE_PHY: u8 = 1 << 2;

/// Lifecycle state of the Bluetooth controller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BtState {
    Uninitialized,
    ControllerReady,
    Advertising,
    Connected,
}

/// Controller identity and BLE capability info returned by [`BtController::init`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControllerInfo {
    /// Bluetooth Core Spec HCI version (e.g. `12` = Bluetooth 5.3).
    pub hci_version: u8,
    /// Vendor HCI revision / subversion (e.g. `0x3481`).
    pub hci_revision: u16,
    /// LMP / Link Layer version (e.g. `12` = Bluetooth 5.3).
    pub lmp_version: u8,
    /// Bluetooth SIG company identifier (e.g. `0x02D9` = Bestechnic).
    pub manufacturer: u16,
    /// LMP / Link Layer subversion (e.g. `0x0001`).
    pub lmp_subversion: u16,
    /// `true` if live BLE advertising (`0xB81D` + `"io-local"`) was accepted by the radio,
    /// `false` when running against an offline stub controller.
    pub ble_advertising: bool,
    /// Number of Stock `1.0.8.13` vendor RF/modem HCI commands accepted (`0x00` status).
    pub vendor_hci_ok: u8,
    /// Total vendor RF/modem HCI commands sent during bring-up.
    pub vendor_hci_total: u8,
}

/// High-level inbound raw H4 event yielded by [`BtController::poll_event`].
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum BtEvent {
    /// An LE peer connected with the given 12-bit connection handle.
    Connected { handle: u16 },
    /// The peer disconnected with the given HCI reason code.
    Disconnected { handle: u16, reason: u8 },
    /// Inbound HCI ACL data packet (L2CAP / ATT / GATT traffic).
    AclData(H4Packet),
    /// Any other inbound HCI event packet.
    HciEvent(H4Packet),
}

/// What ended [`BtController::wait_rx_or_link_work`].
#[allow(clippy::large_enum_variant)]
pub enum LinkWake {
    /// A packet from the controller, for [`BtController::handle_rx_packet`].
    Packet(H4Packet),
    /// Bulk data is waiting or the link needs attention: [`BtController::pump_link_work`].
    Work,
}

/// What to ask the phone for about the connection's timing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ask {
    /// The fast interval, every event used: a long transfer is running.
    Fast,
    /// The relaxed interval, with leave to skip empty events.
    Rest,
    /// The relaxed interval, every event used: the phone refused the other.
    Relaxed,
}

/// Decide what to ask for now, if anything. `busy`: a long transfer is running or just ended.
/// `fast_asked`, `rest_asked`: what the phone was last asked for. `rest_refused`: it said no to
/// skipping events on this connection. `plain_due`: that no has not been followed up yet.
/// `quiet_long_enough`: the connection is old enough to be asked to rest.
fn next_ask(
    busy: bool,
    fast_asked: bool,
    rest_asked: bool,
    rest_refused: bool,
    plain_due: bool,
    quiet_long_enough: bool,
) -> Option<Ask> {
    if busy {
        return (!fast_asked).then_some(Ask::Fast);
    }
    if fast_asked {
        // The transfer is over.
        return Some(if rest_refused { Ask::Relaxed } else { Ask::Rest });
    }
    if plain_due {
        return Some(Ask::Relaxed);
    }
    (!rest_asked && !rest_refused && quiet_long_enough).then_some(Ask::Rest)
}

/// What link work to wait for, worked out before the wait so the wait itself borrows nothing.
enum WorkWait {
    Never,
    Now,
    Frame,
    Timer(u64),
    FrameOrTimer(u64),
}

impl WorkWait {
    async fn wait(self) {
        match self {
            Self::Never => core::future::pending::<()>().await,
            Self::Now => {}
            Self::Frame => bulk::wait_frame().await,
            Self::Timer(ms) => Timer::after(Duration::from_millis(ms)).await,
            Self::FrameOrTimer(ms) => {
                let _ = select(bulk::wait_frame(), Timer::after(Duration::from_millis(ms))).await;
            }
        }
    }
}

/// High-level Bluetooth / BLE peripheral controller built on [`BtTransport`],
/// [`GattServer`], and [`LinkService`].
pub struct BtController {
    transport: BtTransport,
    state: BtState,
    info: Option<ControllerInfo>,
    radio_mode: RadioMode,
    conn_handle: Option<u16>,
    adv_capable: bool,
    /// Advertising at the slow pace ([`SLOW_ADV_INTERVAL`]) rather than the quick one.
    adv_slow: bool,
    /// Advertising was switched off to change its pace and is not on again yet.
    adv_held: bool,
    identity_mac_display: [u8; 6],
    hw_acl_data_len: usize,
    acl_data_len: usize,
    acl_max_pkts: u16,
    acl_in_flight: u16,
    conn_disconnect_seq: u32,
    l2cap: L2capReassembler,
    gatt: GattServer,
    link: LinkService,
    pending_events: Deque<BleAppEvent, 4>,
    /// Pairing with the phone, and reading its notifications once paired.
    smp: Smp,
    ancs: Ancs,
    kept_notifications: ancs::Kept,
    /// What the phone plays, on the same terms (see [`crate::ams`]).
    ams: Ams,
    /// Whether the wearer asked for phone notifications. Nothing pairs until they have.
    notifications_wanted: bool,
    /// The dashboard in use shows what plays, which a phone tells only glasses it has a bond with.
    music_bond: bool,
    /// The phone is to be asked to secure the link once the random numbers have arrived.
    security_request_due: bool,
    /// The phone has been asked to secure this connection.
    security_asked: bool,
    /// The controller can send long packets, and can use the 2M radio speed.
    can_long_packets: bool,
    can_2m: bool,
    /// Interval, latency and timeout the connection began with, from the controller's event.
    conn_params: (u16, u16, u16),
    /// What is still to be asked of the controller for this connection (`TUNE_*`), the command
    /// that is out, and when it went.
    tune_todo: u8,
    tune_inflight: u16,
    tune_sent_ms: u64,
    /// The phone has subscribed and the asking has begun.
    tune_started: bool,
    /// A long transfer was last seen at this time; the fast interval is kept a while after.
    busy_until_ms: u64,
    busy_seen: bool,
    /// The phone has been asked for the fast interval and not yet for the relaxed one.
    fast_asked: bool,
    /// The phone has been asked to let the glasses skip empty events (and with which request);
    /// it said no (it is then not asked again on this connection); the plain relaxed interval
    /// is still to be asked for after that no; and when to ask first.
    rest_asked: bool,
    rest_request: u8,
    rest_refused: bool,
    plain_due: bool,
    /// power: the glasses rest folded and more events may be skipped; that was what the phone
    /// was last asked for; and it said no to it on this connection.
    long_rest: bool,
    long_asked: bool,
    long_refused: bool,
    /// power: the link is put away (no connection, no advertising) until told otherwise.
    link_off: bool,
    rest_due_ms: u64,
    /// What the controller was last asked about sleeping and has not answered; and whether it
    /// may sleep now.
    sleep_asked: Option<(bool, u32)>,
    controller_sleeps: bool,
    /// It said no to being allowed to sleep: not asked again.
    sleep_refused: bool,
    /// The radio's own part of the bring-up went through: its memory and mailbox are there.
    radio_up: bool,
    /// Identifier of the next request on the signalling channel.
    signal_id: u8,
    /// How many turns running the bulk queue was found at least half full.
    bulk_pressure: u8,
}

impl BtController {
    /// Wrap an initialized [`BtTransport`] in a new controller instance.
    pub fn new(transport: BtTransport) -> Self {
        Self {
            transport,
            state: BtState::Uninitialized,
            info: None,
            radio_mode: RadioMode::VirtualController,
            conn_handle: None,
            adv_capable: false,
            adv_slow: false,
            adv_held: false,
            identity_mac_display: VIRTUAL_MAC_DISPLAY,
            hw_acl_data_len: DEFAULT_ACL_DATA_LEN,
            acl_data_len: DEFAULT_ACL_DATA_LEN,
            acl_max_pkts: 8,
            acl_in_flight: 0,
            conn_disconnect_seq: 0,
            l2cap: L2capReassembler::new(),
            gatt: GattServer::new(DEFAULT_DEVICE_NAME, VIRTUAL_MAC_DISPLAY),
            link: LinkService::new(DEFAULT_DEVICE_NAME, VIRTUAL_MAC_DISPLAY),
            pending_events: Deque::new(),
            smp: Smp::new(),
            ancs: Ancs::new(),
            kept_notifications: ancs::Kept::NOTHING,
            ams: Ams::new(),
            notifications_wanted: false,
            music_bond: false,
            security_request_due: false,
            security_asked: false,
            can_long_packets: false,
            can_2m: false,
            conn_params: (0, 0, 0),
            tune_todo: 0,
            tune_inflight: 0,
            tune_sent_ms: 0,
            tune_started: false,
            busy_until_ms: 0,
            busy_seen: false,
            fast_asked: false,
            rest_asked: false,
            rest_request: 0,
            rest_refused: false,
            plain_due: false,
            long_rest: false,
            long_asked: false,
            long_refused: false,
            link_off: false,
            rest_due_ms: 0,
            sleep_asked: None,
            controller_sleeps: false,
            sleep_refused: false,
            radio_up: false,
            signal_id: 0,
            bulk_pressure: 0,
        }
    }

    /// Initialize the underlying hardware [`BtTransport`] and construct a controller.
    pub fn from_hardware() -> Self {
        Self::new(BtTransport::init())
    }

    /// Run the full HCI & BLE bring-up sequence.
    ///
    /// When compiled with `cfg(has_bt_radio_blob)` (`target/bt_radio.bin` present),
    /// automatically executes [`radio::start_real_silicon_radio_with_blob`] first,
    /// then performs HCI reset, version check, vendor wake, event masks, MAC setup,
    /// and BLE advertising (`0xB81D` + `"io-local"`).
    pub async fn init(&mut self) -> Result<ControllerInfo, BtError> {
        self.init_with_firmware(radio::embedded_radio_blob()).await
    }

    /// Optionally bring up the BEST1700 BT radio core with `radio_blob`, then run
    /// the full HCI initialization and BLE advertising setup.
    pub async fn init_with_firmware(
        &mut self,
        radio_blob: Option<&[u8]>,
    ) -> Result<ControllerInfo, BtError> {
        // 0. Real-silicon radio core, RF transceiver, and digital modem bring-up
        let (vendor_hci_ok, vendor_hci_total) = if let Some(blob) = radio_blob {
            self.radio_mode = radio::start_real_silicon_radio_with_blob(blob)?;
            self.transport.rearm_mailbox();
            self.controller_sleeps = false;
            self.sleep_asked = None;
            // Send Stock 1.0.8.13 `btdrv_hciprocess` vendor HCI calibration & TX power tables
            // BEFORE host `HCI_RESET`, matching Stock `btdrv_start_bt` (`0x10469326`).
            let (ok_cnt, tot_cnt) = crate::rf_init::send_vendor_hci_init(&mut self.transport).await?;
            log_println!("[BT] vendor RF HCI init: {}/{} accepted", ok_cnt, tot_cnt);
            (ok_cnt, tot_cnt)
        } else {
            self.radio_mode = RadioMode::VirtualController;
            (0, 0)
        };
        self.radio_up = true;

        self.bring_up_host(vendor_hci_ok, vendor_hci_total).await
    }

    /// Start the running controller afresh, without a restart of the glasses: the second half of
    /// the bring-up, from the HCI reset on, with the very commands sent at every start.
    ///
    /// The first half is NOT run again and must not be. `start_real_silicon_radio_with_blob`
    /// only ever releases the radio's processor from reset: on one that is running it would
    /// copy the program over the code being executed, go through the power-domain steps of a
    /// cold start, and restart nothing. A controller that does not answer a command is
    /// therefore beyond this, and only a restart of the glasses brings it back.
    ///
    /// Any connection is gone afterwards; its handle comes back with whether the controller
    /// answered to the end and is advertising.
    pub async fn restart_host(&mut self) -> (bool, Option<u16>) {
        let lost = self.conn_handle.take();
        if lost.is_some() {
            self.end_session();
            self.pending_events.clear();
        }
        self.state = BtState::Uninitialized;
        self.adv_held = false;
        if !self.radio_up {
            // It never got as far as taking commands: only a whole start can help.
            return (false, lost);
        }
        // Nothing but a command may reach a controller that may be asleep: not its memory.
        if self.may_be_asleep() && !self.keep_awake().await {
            return (false, lost);
        }
        crate::hci::forget_silence();
        let (ok, total) = self.info.map_or((0, 0), |info| (info.vendor_hci_ok, info.vendor_hci_total));
        let up = matches!(self.bring_up_host(ok, total).await, Ok(info) if info.ble_advertising);
        (up, lost)
    }

    /// From the HCI reset to advertising.
    async fn bring_up_host(&mut self, vendor_hci_ok: u8, vendor_hci_total: u8) -> Result<ControllerInfo, BtError> {
        // Resolve device MAC from read-only factory NOR record (or virtual fallback)
        let (classic_le, le_le, display_mac) = match radio::read_factory_bt_addresses() {
            Some(fac) => (fac.classic_le, fac.le_le, fac.le_display()),
            None => (VIRTUAL_MAC_LE, VIRTUAL_MAC_LE, VIRTUAL_MAC_DISPLAY),
        };
        self.identity_mac_display = display_mac;
        // Bonds are made with the public address the glasses advertise from, and with a key
        // derived from this pair's factory record.
        self.smp.set_own_address(le_le);
        let mut material = [0u8; 0x400];
        if radio::read_factory_material(&mut material) {
            self.smp.set_root_key(crate::smp::root_key(&material));
        } else {
            self.smp.set_root_key(crate::smp::root_key(&le_le));
        }
        self.gatt.set_identity_mac(display_mac);
        self.link.set_identity_mac(display_mac);

        // 1. HCI Reset (0x0C03)
        let reset_evt = self
            .transport
            .send_cmd_wait_event(HCI_RESET, &[], CMD_TIMEOUT)
            .await?;
        expect_status(&reset_evt, HCI_RESET)?;
        self.transport.forget_inbound();

        // 2. Read Local Version Information (0x1001)
        let ver_evt = self
            .transport
            .send_cmd_wait_event(HCI_READ_LOCAL_VERSION, &[], CMD_TIMEOUT)
            .await?;
        let ver_params = ver_evt
            .command_complete_params(HCI_READ_LOCAL_VERSION)
            .ok_or(BtError::MalformedEvent)?;
        if ver_params.len() < 9 {
            return Err(BtError::MalformedEvent);
        }
        if ver_params[0] != HCI_STATUS_SUCCESS {
            return Err(BtError::HciStatus {
                opcode: HCI_READ_LOCAL_VERSION,
                status: ver_params[0],
            });
        }
        let hci_version = ver_params[1];
        let hci_revision = u16::from_le_bytes([ver_params[2], ver_params[3]]);
        let lmp_version = ver_params[4];
        let manufacturer = u16::from_le_bytes([ver_params[5], ver_params[6]]);
        let lmp_subversion = u16::from_le_bytes([ver_params[7], ver_params[8]]);

        // 3. Vendor Controller Awake (0xFC77) — byte 0 = 0x00 inhibits BTC deep sleep
        const WAKE_PARAMS: [u8; 8] = [0x00, 0x01, 0xD0, 0x07, 0x32, 0x00, 0x00, 0x00];
        let wake_evt = self
            .transport
            .send_cmd_wait_event(HCI_BES_CONTROLLER_AWAKE, &WAKE_PARAMS, CMD_TIMEOUT)
            .await?;
        let wake_status = extract_status(&wake_evt, HCI_BES_CONTROLLER_AWAKE)?;
        if wake_status != HCI_STATUS_SUCCESS && !is_unsupported_le(wake_status) {
            return Err(BtError::HciStatus {
                opcode: HCI_BES_CONTROLLER_AWAKE,
                status: wake_status,
            });
        }

        // 4. Query controller ACL buffer sizes (0x1005 & 0x2002) for safe L2CAP fragmentation
        self.query_buffer_sizes().await?;

        // 5. Set Event Mask (0x0C01) & LE Set Event Mask (0x2001) so LE Connection Complete fires
        const EVT_MASK: [u8; 8] = [0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x3F];
        let _ = self.send_optional_cmd(HCI_SET_EVENT_MASK, &EVT_MASK).await?;

        const LE_EVT_MASK: [u8; 8] = [0xFF, 0x0B, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        let _ = self
            .send_optional_cmd(HCI_LE_SET_EVENT_MASK, &LE_EVT_MASK)
            .await?;

        // 5b. Long packets and the 2M radio speed, for every connection from now on.
        self.prepare_fast_link().await;

        // 6. Configure Public BD_ADDR (BES vendor 0xFC72) & Static Random Address (0x2005)
        let mut bes_le = [0u8; 7];
        bes_le[0] = 0x01; // selector 1 = LE public address
        bes_le[1..7].copy_from_slice(&le_le);
        let _ = self.send_optional_cmd(HCI_BES_SET_BD_ADDR, &bes_le).await?;

        let mut bes_classic = [0u8; 7];
        bes_classic[0] = 0x00; // selector 0 = Classic public address
        bes_classic[1..7].copy_from_slice(&classic_le);
        let _ = self
            .send_optional_cmd(HCI_BES_SET_BD_ADDR, &bes_classic)
            .await?;

        let mut random_addr = le_le;
        random_addr[5] |= 0xC0; // Static random address requires two MSBs = 11
        let _ = self
            .send_optional_cmd(HCI_LE_SET_RANDOM_ADDRESS, &random_addr)
            .await?;

        self.state = BtState::ControllerReady;
        self.acl_in_flight = 0;
        let _ = self.transport.take_acl_completed();
        self.conn_disconnect_seq = self.transport.disconnect_event_seq();

        // 7. Configure and enable BLE advertising (gracefully tolerate offline stub 0x01)
        let ble_advertising = match self.start_advertising(DEFAULT_DEVICE_NAME).await {
            Ok(runs) => runs,
            Err(err) => {
                // It can, and did not: whoever watches the link tries again.
                self.adv_capable = true;
                return Err(err);
            }
        };
        self.adv_capable |= ble_advertising;

        let info = ControllerInfo {
            hci_version,
            hci_revision,
            lmp_version,
            manufacturer,
            lmp_subversion,
            ble_advertising,
            vendor_hci_ok,
            vendor_hci_total,
        };
        self.info = Some(info);
        log_println!(
            "[BT] HCI ready | ver={} rev=0x{:04X} mfg=0x{:04X} | acl={}B x{} | blob={} | ble_adv={}",
            info.hci_version,
            info.hci_revision,
            info.manufacturer,
            self.acl_data_len,
            self.acl_max_pkts,
            radio::has_embedded_radio_blob(),
            info.ble_advertising
        );
        Ok(info)
    }

    async fn query_buffer_sizes(&mut self) -> Result<(), BtError> {
        let mut br_len = 0usize;
        let mut br_pkts = 0u16;
        if let Ok(evt) = self
            .transport
            .send_cmd_wait_event(HCI_READ_BUFFER_SIZE, &[], CMD_TIMEOUT)
            .await
            && let Some(p) = evt.command_complete_params(HCI_READ_BUFFER_SIZE)
            && p.len() >= 8
            && p[0] == HCI_STATUS_SUCCESS
        {
            br_len = u16::from_le_bytes([p[1], p[2]]) as usize;
            br_pkts = u16::from_le_bytes([p[4], p[5]]);
        }

        if let Ok(evt) = self
            .transport
            .send_cmd_wait_event(HCI_LE_READ_BUFFER_SIZE, &[], CMD_TIMEOUT)
            .await
            && let Some(p) = evt.command_complete_params(HCI_LE_READ_BUFFER_SIZE)
            && p.len() >= 4
            && p[0] == HCI_STATUS_SUCCESS
        {
            let le_len = u16::from_le_bytes([p[1], p[2]]) as usize;
            let le_pkts = p[3] as u16;
            if le_len > 0 && le_pkts > 0 {
                let clamped = le_len.clamp(27, MAX_H4_PACKET_SIZE - 5);
                self.hw_acl_data_len = clamped;
                self.acl_data_len = clamped;
                self.acl_max_pkts = le_pkts;
                return Ok(());
            }
        }

        if br_len > 0 && br_pkts > 0 {
            let clamped = br_len.clamp(27, MAX_H4_PACKET_SIZE - 5);
            self.hw_acl_data_len = clamped;
            self.acl_data_len = clamped;
            self.acl_max_pkts = br_pkts;
        }
        Ok(())
    }

    /// Ask the controller something whose answer is only wanted if it has one: the parameters
    /// of its Command Complete after the status byte, or `None` (logged) for a refusal, a
    /// timeout or anything unexpected. Never fails the bring-up.
    async fn ask_controller(&mut self, opcode: u16, params: &[u8], out: &mut [u8]) -> Option<usize> {
        let evt = match self.transport.send_cmd_wait_event(opcode, params, CMD_TIMEOUT).await {
            Ok(evt) => evt,
            Err(err) => {
                log_println!("[BLE] controller did not answer 0x{:04X}: {:?}", opcode, err);
                return None;
            }
        };
        match evt.command_complete_params(opcode) {
            Some(p) if p.first() == Some(&HCI_STATUS_SUCCESS) => {
                let len = (p.len() - 1).min(out.len());
                out[..len].copy_from_slice(&p[1..1 + len]);
                Some(len)
            }
            Some(p) => {
                log_println!("[BLE] controller refused 0x{:04X}: status 0x{:02X}", opcode, p.first().copied().unwrap_or(0xFF));
                None
            }
            None => {
                log_println!("[BLE] controller refused 0x{:04X}: status 0x{:02X}", opcode, evt.command_status(opcode).unwrap_or(0xFF));
                None
            }
        }
    }

    /// Before advertising: find out what the controller can do, and have it offer long packets
    /// and both radio speeds to whoever connects. All of it is standard HCI; none of it is
    /// needed for the link to work, so every refusal is logged and passed over.
    async fn prepare_fast_link(&mut self) {
        let mut out = [0u8; 8];
        // LE Read Local Supported Features: bit 5 long packets, bit 8 the 2M speed.
        let Some(8) = self.ask_controller(HCI_LE_READ_LOCAL_SUPPORTED_FEATURES, &[], &mut out).await else {
            log_println!("[BLE] controller features unknown: link left as it is");
            return;
        };
        self.can_long_packets = out[0] & (1 << 5) != 0;
        self.can_2m = out[1] & (1 << 0) != 0;
        log_println!(
            "[BLE] controller features {:02X}{:02X}{:02X}{:02X} long_packets={} 2m={} param_request={}",
            out[3], out[2], out[1], out[0],
            self.can_long_packets,
            self.can_2m,
            out[0] & (1 << 1) != 0
        );
        if self.can_long_packets {
            let mut most = (LONG_PACKET_OCTETS, LONG_PACKET_TIME_US);
            // LE Read Maximum Data Length: never ask for more than the controller has.
            if let Some(8) = self.ask_controller(HCI_LE_READ_MAXIMUM_DATA_LENGTH, &[], &mut out).await {
                let octets = u16::from_le_bytes([out[0], out[1]]);
                let time = u16::from_le_bytes([out[2], out[3]]);
                log_println!(
                    "[BLE] controller packets: tx {}B/{}us rx {}B/{}us at most",
                    octets, time,
                    u16::from_le_bytes([out[4], out[5]]),
                    u16::from_le_bytes([out[6], out[7]])
                );
                most = (most.0.min(octets).max(27), most.1.min(time).max(328));
            }
            if let Some(4) = self.ask_controller(HCI_LE_READ_SUGGESTED_DEFAULT_DATA_LENGTH, &[], &mut out).await {
                log_println!(
                    "[BLE] controller default packet was {}B/{}us",
                    u16::from_le_bytes([out[0], out[1]]),
                    u16::from_le_bytes([out[2], out[3]])
                );
            }
            // LE Write Suggested Default Data Length: what new connections start out offering.
            let mut params = [0u8; 4];
            params[..2].copy_from_slice(&most.0.to_le_bytes());
            params[2..].copy_from_slice(&most.1.to_le_bytes());
            if self.ask_controller(HCI_LE_WRITE_SUGGESTED_DEFAULT_DATA_LENGTH, &params, &mut out).await.is_some() {
                log_println!("[BLE] controller default packet now {}B/{}us", most.0, most.1);
            }
        }
        if self.can_2m {
            // LE Set Default PHY: the glasses will send and receive at 1M or 2M, as the phone likes.
            if self.ask_controller(HCI_LE_SET_DEFAULT_PHY, &[0x00, 0x03, 0x03], &mut out).await.is_some() {
                log_println!("[BLE] controller will take 1M or 2M");
            }
        }
    }

    async fn send_optional_cmd(&mut self, opcode: u16, params: &[u8]) -> Result<bool, BtError> {
        let evt = self
            .transport
            .send_cmd_wait_event(opcode, params, CMD_TIMEOUT)
            .await?;
        let status = extract_status(&evt, opcode)?;
        if status == HCI_STATUS_SUCCESS {
            Ok(true)
        } else if is_unsupported_le(status) {
            Ok(false)
        } else {
            // Non-fatal vendor/optional mismatch is logged but does not abort bring-up.
            log_println!("[BT] optional cmd 0x{:04X} status=0x{:02X}", opcode, status);
            Ok(false)
        }
    }

    /// Configure BLE `ADV_IND` advertising with RNLink service UUID `0xB81D`,
    /// Complete Local Name `device_name`, and RayNeo Scan Response data, then enable advertising.
    ///
    /// Returns `Ok(true)` if accepted by the controller, or `Ok(false)` if the controller
    /// responds with `0x01` (Unknown HCI Command) / `0x11` (Unsupported Feature), as in
    /// Renode's offline HCI stub mode.
    pub async fn start_advertising(&mut self, device_name: &str) -> Result<bool, BtError> {
        self.gatt.set_device_name(device_name);
        self.link.set_device_name(device_name);

        // LE Set Advertising Parameters (0x2006) — 15 bytes:
        // Interval 30 ms..60 ms (0x0030..0x0060), ADV_IND (0x00), Public own/peer addr,
        // Channels 37|38|39 (0x07), Allow scan & connect from any (0x00).
        // Setting everything up afresh (at the start, after a phone has gone) is at the quick pace.
        self.adv_slow = false;
        self.adv_held = false;
        let adv_params = advertising_parameters(false);
        let p_evt = self
            .transport
            .send_cmd_wait_event(HCI_LE_SET_ADVERTISING_PARAMETERS, &adv_params, CMD_TIMEOUT)
            .await?;
        let p_status = extract_status(&p_evt, HCI_LE_SET_ADVERTISING_PARAMETERS)?;
        if is_unsupported_le(p_status) {
            self.state = BtState::ControllerReady;
            return Ok(false);
        }
        if p_status != HCI_STATUS_SUCCESS {
            return Err(BtError::HciStatus {
                opcode: HCI_LE_SET_ADVERTISING_PARAMETERS,
                status: p_status,
            });
        }

        // LE Set Advertising Data (0x2008) — 32 bytes: [len, ad_bytes[31]]
        let adv_data = build_advertising_data(RNLINK_SERVICE_UUID_16, device_name);
        let d_evt = self
            .transport
            .send_cmd_wait_event(HCI_LE_SET_ADVERTISING_DATA, &adv_data, CMD_TIMEOUT)
            .await?;
        let d_status = extract_status(&d_evt, HCI_LE_SET_ADVERTISING_DATA)?;
        if is_unsupported_le(d_status) {
            self.state = BtState::ControllerReady;
            return Ok(false);
        }
        if d_status != HCI_STATUS_SUCCESS {
            return Err(BtError::HciStatus {
                opcode: HCI_LE_SET_ADVERTISING_DATA,
                status: d_status,
            });
        }

        // LE Set Scan Response Data (0x2009) — 32 bytes: RayNeo manufacturer metadata
        let scan_rsp = build_scan_response_data(self.identity_mac_display);
        let s_evt = self
            .transport
            .send_cmd_wait_event(HCI_LE_SET_SCAN_RESPONSE_DATA, &scan_rsp, CMD_TIMEOUT)
            .await?;
        let s_status = extract_status(&s_evt, HCI_LE_SET_SCAN_RESPONSE_DATA)?;
        if is_unsupported_le(s_status) {
            self.state = BtState::ControllerReady;
            return Ok(false);
        }
        if s_status != HCI_STATUS_SUCCESS {
            return Err(BtError::HciStatus {
                opcode: HCI_LE_SET_SCAN_RESPONSE_DATA,
                status: s_status,
            });
        }

        // LE Set Advertising Enable (0x200A) — 1 byte: 0x01 (Enable)
        let e_evt = self
            .transport
            .send_cmd_wait_event(HCI_LE_SET_ADVERTISING_ENABLE, &[0x01], CMD_TIMEOUT)
            .await?;
        let e_status = extract_status(&e_evt, HCI_LE_SET_ADVERTISING_ENABLE)?;
        if is_unsupported_le(e_status) {
            self.state = BtState::ControllerReady;
            return Ok(false);
        }
        if e_status != HCI_STATUS_SUCCESS {
            return Err(BtError::HciStatus {
                opcode: HCI_LE_SET_ADVERTISING_ENABLE,
                status: e_status,
            });
        }

        self.state = BtState::Advertising;
        Ok(true)
    }

    /// Whether the controller has been told it may sleep between its radio events.
    pub fn controller_sleeps(&self) -> bool {
        self.controller_sleeps
    }

    /// Tell the controller it may sleep between its radio events, or must stay awake: the
    /// stock firmware's own command (0xFC77), which it sends with "may sleep" once its
    /// Bluetooth stack is up. The other seven bytes are stock's: woken from outside, and how
    /// often and for how long it trims its slow clock. The answer is picked up as it comes
    /// (`handle_link_event`); from then on the mailbox leaves the controller's memory alone.
    /// Going back to "awake", its memory is left alone until it has answered.
    pub async fn ask_controller_sleep(&mut self, on: bool) -> bool {
        // An answer lost on the way (taken by another command's wait) is asked for again, and
        // so is a command the controller did not take: two seconds apart either way, and never
        // while another command of this task's is waiting for its answer.
        if self.state == BtState::Uninitialized || (self.tune_inflight != 0 && self.sleep_asked.is_none()) {
            return false;
        }
        if let Some((_, at)) = self.sleep_asked {
            // Another command still without its answer after five seconds will not get one.
            let wait = if self.tune_inflight != 0 { 5_000 } else { 2_000 };
            if (uptime_ms() as u32).wrapping_sub(at) < wait {
                return false;
            }
            // Not a word in answer. Anything it has said since starts this count again.
            crate::hci::count_silence();
        }
        self.send_sleep_setting(on).await
    }

    /// Whether the controller still answers: told to stay awake, which it is already. For when
    /// it has not said anything for a long while (any command of this task's still without an
    /// answer never gets one). The answer is picked up as it comes; [`Self::sleep_owed`] until then.
    pub async fn probe(&mut self) {
        if self.state != BtState::Uninitialized && !self.may_be_asleep() && self.sleep_asked.is_none() {
            self.send_sleep_setting(false).await;
        }
    }

    /// Whether the controller still owes an answer about its sleep: ask again in two seconds.
    pub fn sleep_owed(&self) -> bool {
        self.sleep_asked.is_some()
    }

    async fn send_sleep_setting(&mut self, on: bool) -> bool {
        let sent = self.transport.send_cmd(HCI_VS_SLEEP_SETTING, &[on as u8, 0x01, 0xD0, 0x07, 0x32, 0x00, 0x00, 0x00]).await.is_ok();
        self.sleep_asked = Some((on, uptime_ms() as u32));
        if on {
            // From the asking, not the answer: if the answer is lost the controller may be
            // asleep all the same. (The command itself went with the entry written as always.)
            crate::hci::controller_may_sleep(true);
        }
        sent
    }

    /// Whether the controller may be asleep now: it said it would be, or it was allowed to and
    /// its answer has not come.
    pub fn may_be_asleep(&self) -> bool {
        self.controller_sleeps || self.sleep_asked.is_some_and(|(on, _)| on) || crate::hci::controller_may_be_asleep()
    }

    /// Whether it refused to be allowed to sleep, since the start.
    pub fn sleep_refused(&self) -> bool {
        self.sleep_refused
    }

    /// Tell the controller to stay awake and wait until it says so. Only without a connection:
    /// a phone's packet that came during the wait would be lost. `false`: it did not answer,
    /// and its memory must go on being left alone.
    async fn keep_awake(&mut self) -> bool {
        // An answer still owed to an earlier asking comes first and says nothing of this one.
        let mut owed = self.sleep_asked.take().is_some();
        let mut tries = 0;
        while tries < AWAKE_ATTEMPTS {
            let answer = self
                .transport
                .send_cmd_wait_event(HCI_VS_SLEEP_SETTING, &[0x00, 0x01, 0xD0, 0x07, 0x32, 0x00, 0x00, 0x00], CMD_TIMEOUT)
                .await;
            if matches!(answer.as_ref().map(|evt| extract_status(evt, HCI_VS_SLEEP_SETTING)), Ok(Ok(HCI_STATUS_SUCCESS))) {
                if !owed {
                    self.controller_sleeps = false;
                    crate::hci::controller_may_sleep(false);
                    log_println!("[PWR] radio: the controller stays awake: taken");
                    return true;
                }
                owed = false;
                continue;
            }
            tries += 1;
        }
        log_println!("[PWR] radio: the controller did NOT answer when told to stay awake");
        false
    }

    /// Whether the glasses are advertising as far as the controller has said: it took the
    /// command to, and has not been told to stop since.
    pub fn advertising_confirmed(&self) -> bool {
        self.state == BtState::Advertising && self.conn_handle.is_none() && !self.adv_held
    }

    /// Whether this controller has ever advertised, or has not been brought up at all (the
    /// simulator's stand-in answers but cannot advertise: nothing to mend there).
    pub fn can_advertise(&self) -> bool {
        self.adv_capable || self.state == BtState::Uninitialized
    }

    /// Set advertising up afresh whatever is believed of it: stopped, then every setting and the
    /// start again, at the quick pace, each answered. Returns whether it runs. `false` also
    /// when a packet came first (it may be a phone connecting): handle it and look again.
    pub async fn advertise_afresh(&mut self) -> bool {
        if self.state == BtState::Uninitialized || self.conn_handle.is_some() || self.link_off || !self.adv_capable || self.transport.has_rx() {
            return false;
        }
        self.state = BtState::ControllerReady;
        self.adv_held = false;
        if self.may_be_asleep() && !self.keep_awake().await {
            return false;
        }
        // Its answer may be that it was not advertising; only silence matters.
        if self.transport.send_cmd_wait_event(HCI_LE_SET_ADVERTISING_ENABLE, &[0x00], CMD_TIMEOUT).await.is_err() || self.transport.has_rx() {
            return false;
        }
        self.resume_advertising_after_disconnect().await;
        self.advertising_confirmed()
    }

    /// power: while the glasses rest folded, ask the phone to let more connection events be
    /// skipped ([`LONG_REST_LATENCY`]); back to the usual number when they are opened. The
    /// asking itself is done by the link's own work, the next time the link is quiet.
    pub fn set_long_rest(&mut self, on: bool) {
        if self.long_rest != on {
            self.long_rest = on;
            if !self.rest_refused && !(on && self.long_refused) {
                self.rest_asked = false;
            }
        }
    }

    /// Whether the link is put away ([`Self::set_link_off`]).
    pub fn link_off(&self) -> bool {
        self.link_off
    }

    /// power: put the link away (tell the phone the link is ending, stop advertising) or bring
    /// it back (advertise again, quickly). What stock does in its deep sleep ("Disable BT and
    /// BLE"). Returns whether the link now stands as asked; `false` means "handle what comes
    /// in and call again" (the end of the connection is an event still to come).
    pub async fn set_link_off(&mut self, off: bool) -> bool {
        if self.state == BtState::Uninitialized || !self.adv_capable {
            return false;
        }
        self.link_off = off;
        if off {
            if self.conn_handle.is_some() {
                self.hang_up().await;
                return false;
            }
            if self.state == BtState::Advertising {
                let stopped = self.stop_advertising().await.is_ok();
                log_println!("[BT] link put away: advertising {}", if stopped { "stopped" } else { "NOT stopped" });
                return stopped;
            }
            true
        } else {
            if self.conn_handle.is_none() && self.state != BtState::Advertising && (!self.may_be_asleep() || self.keep_awake().await) {
                self.resume_advertising_after_disconnect().await;
                log_println!("[BT] link brought back: advertising {}", if self.state == BtState::Advertising { "again" } else { "NOT started" });
            }
            self.conn_handle.is_some() || self.state == BtState::Advertising
        }
    }

    /// Whether the glasses are advertising with no phone connected, and if so whether slowly.
    pub fn advertising_pace(&self) -> Option<bool> {
        (self.state == BtState::Advertising && self.conn_handle.is_none()).then_some(self.adv_slow)
    }

    /// Whether a change of pace was begun and not finished (a packet came in the middle):
    /// [`Self::pace_advertising`] is to be called again soon.
    pub fn advertising_held(&self) -> bool {
        self.adv_held && self.state == BtState::Advertising && self.conn_handle.is_none()
    }

    /// Advertise slowly (a phone that has been away half a minute is not about to appear in
    /// the next tenth of a second) or quickly again. The controller only takes a new interval
    /// with advertising off, so it is switched off, told, and switched on. Returns whether the
    /// pace is now the one asked for. `false` means "handle what has come in and call again":
    /// a packet came in the middle (a phone connecting stops the advertising by itself, and
    /// must not find it switched on again), or the controller said no.
    pub async fn pace_advertising(&mut self, slow: bool) -> bool {
        if self.state != BtState::Advertising || self.conn_handle.is_some() || self.transport.has_rx() {
            return false;
        }
        let done = |answer: &Result<H4Packet, BtError>, opcode: u16| {
            matches!(answer.as_ref().map(|evt| extract_status(evt, opcode)), Ok(Ok(HCI_STATUS_SUCCESS)))
        };
        if !self.adv_held {
            let off = self.transport.send_cmd_wait_event(HCI_LE_SET_ADVERTISING_ENABLE, &[0x00], CMD_TIMEOUT).await;
            if !done(&off, HCI_LE_SET_ADVERTISING_ENABLE) {
                log_println!("[BT] advertising pace: the controller would not stop advertising; left as it was");
                return false;
            }
            self.adv_held = true;
            if self.transport.has_rx() {
                return false;
            }
        }
        let told = self
            .transport
            .send_cmd_wait_event(HCI_LE_SET_ADVERTISING_PARAMETERS, &advertising_parameters(slow), CMD_TIMEOUT)
            .await;
        let taken = done(&told, HCI_LE_SET_ADVERTISING_PARAMETERS);
        if self.transport.has_rx() {
            return false;
        }
        let on = self.transport.send_cmd_wait_event(HCI_LE_SET_ADVERTISING_ENABLE, &[0x01], CMD_TIMEOUT).await;
        let running = done(&on, HCI_LE_SET_ADVERTISING_ENABLE);
        if running {
            self.adv_held = false;
            if taken {
                self.adv_slow = slow;
            }
        }
        log_println!(
            "[BT] advertising {}: interval {}, advertising again {}",
            if slow { "slowly, no phone for a while" } else { "quickly" },
            if taken { "taken" } else { "refused" },
            if running { "yes" } else { "NO, will try again" }
        );
        taken && running
    }

    /// Disable BLE advertising (`0x200A`, param `[0x00]`).
    pub async fn stop_advertising(&mut self) -> Result<(), BtError> {
        let evt = self
            .transport
            .send_cmd_wait_event(HCI_LE_SET_ADVERTISING_ENABLE, &[0x00], CMD_TIMEOUT)
            .await?;
        let status = extract_status(&evt, HCI_LE_SET_ADVERTISING_ENABLE)?;
        if status == HCI_STATUS_SUCCESS || is_unsupported_le(status) {
            if self.state == BtState::Advertising {
                self.state = BtState::ControllerReady;
            }
            if let Some(info) = self.info.as_mut() {
                info.ble_advertising = false;
            }
            Ok(())
        } else {
            Err(BtError::HciStatus {
                opcode: HCI_LE_SET_ADVERTISING_ENABLE,
                status,
            })
        }
    }

    /// Tell the phone the link is ending (`0x0406`, reason `0x13`, "remote user terminated").
    ///
    /// Called before a restart the glasses chose. Without it the phone learns the glasses are
    /// gone only when its own silence timer runs out, and waits that long before it looks again.
    /// Returns whether the controller took the command; `false` with no link.
    pub async fn hang_up(&mut self) -> bool {
        let Some(handle) = self.conn_handle else {
            return false;
        };
        let params = [handle as u8, (handle >> 8) as u8 & 0x0F, 0x13];
        match self
            .transport
            .send_cmd_wait_event(HCI_DISCONNECT, &params, CMD_TIMEOUT)
            .await
        {
            Ok(evt) => {
                let status = extract_status(&evt, HCI_DISCONNECT).unwrap_or(0xFF);
                log_println!("[BLE] told the phone the link is ending: status=0x{:02X}", status);
                status == HCI_STATUS_SUCCESS
            }
            Err(_) => {
                log_println!("[BLE] the controller did not answer the request to end the link");
                false
            }
        }
    }

    /// Await the next inbound H4 packet and update controller connection state.
    pub async fn poll_event(&mut self) -> BtEvent {
        let pkt = self.transport.recv_h4().await;
        self.process_inbound(pkt)
    }

    /// Non-blocking poll for an inbound H4 packet.
    pub fn try_poll_event(&mut self) -> Option<BtEvent> {
        let pkt = self.transport.try_recv_h4()?;
        Some(self.process_inbound(pkt))
    }

    /// Cancel-safely await the next raw inbound H4 packet from the controller RX queue.
    ///
    /// This method ONLY awaits `self.transport.recv_h4().await` — it performs zero
    /// HCI/mailbox TX and does not mutate controller state. Callers can safely race
    /// `bt.wait_rx_packet()` inside `embassy_futures::select` against outbound
    /// glasses->phone notification channels without risking mid-packet TX corruption.
    ///
    /// Pass the returned [`H4Packet`] directly into [`Self::handle_rx_packet`] (run to
    /// completion outside `select`), then drain any additional queued events via
    /// [`Self::pop_pending_event`].
    pub async fn wait_rx_packet(&mut self) -> H4Packet {
        self.transport.recv_h4().await
    }

    /// Pop the next queued [`BleAppEvent`] without waiting for another H4 packet.
    ///
    /// Callers using the cancel-safe [`Self::wait_rx_packet`] / [`Self::handle_rx_packet`]
    /// split should drain `pop_pending_event()` after each `handle_rx_packet` call so
    /// multiple RNLink frames coalesced in a single ATT write are delivered immediately.
    #[inline]
    pub fn pop_pending_event(&mut self) -> Option<BleAppEvent> {
        self.pending_events.pop_front()
    }

    /// Process an already-received [`H4Packet`] to completion without cancellation.
    ///
    /// Drives connection/disconnection lifecycle (including auto re-advertising on
    /// disconnect), LE connection parameter negotiation, L2CAP reassembly, ATT/GATT
    /// server responses, `0x10` OpenRayneo guest authentication, `0x09` OTA preflight,
    /// `0xF3` diagnostics & Fast Rust OTA, and `0x0F`/`0x15`/`0xF0`/`0xF1` application
    /// message passthrough, returning the next ready [`BleAppEvent`] (if any).
    pub async fn handle_rx_packet<D: DiagProvider>(
        &mut self,
        pkt: H4Packet,
        diag: &mut D,
    ) -> Option<BleAppEvent> {
        self.sync_acl_credits();

        match self.process_inbound(pkt) {
            BtEvent::Connected { handle } => {
                self.l2cap.reset();
                self.gatt.reset_connection();
                self.link.reset_session();
                self.acl_in_flight = 0;
                self.acl_data_len = self.hw_acl_data_len;
                let _ = self.transport.take_acl_completed();
                self.conn_disconnect_seq = self.transport.disconnect_event_seq();
                self.pending_events.clear();
                self.ancs.reset();
                self.ams.reset();
                log_println!("[BT] LE connected | handle=0x{:04X}", handle);
                self.begin_link_facts();
                self.security_request_due = false;
                self.security_asked = false;
                if self.wants_bond() {
                    self.secure_link(handle).await;
                }
                Some(BleAppEvent::Connected { handle })
            }
            BtEvent::Disconnected { handle, reason } => {
                self.end_session();
                log_println!(
                    "[BT] at {} ms LE disconnected | handle=0x{:04X} reason=0x{:02X}",
                    uptime_ms(),
                    handle,
                    reason
                );
                // Awake first: advertising set up by a controller that sleeps may never be on the
                // air. One that does not answer is not asked to advertise either; that is seen
                // to by whoever watches `advertising_confirmed`.
                let awake = !self.may_be_asleep() || self.keep_awake().await;
                if awake && self.adv_capable && !self.link_off {
                    self.resume_advertising_after_disconnect().await;
                }
                self.pending_events.clear();
                Some(BleAppEvent::Disconnected { handle, reason })
            }
            BtEvent::AclData(pkt) => self.handle_acl_packet(&pkt, diag).await,
            BtEvent::HciEvent(pkt) => {
                let bytes = pkt.as_slice();
                // Reply to LE Remote Connection Parameter Request (subevent 0x06) with 0x2020 so
                // Android CONNECTION_PRIORITY_HIGH succeeds instead of hitting 40s LL timeout 0x22!
                if bytes.len() >= 14
                    && bytes[1] == EVT_LE_META
                    && bytes[3] == LE_SUBEVT_REMOTE_CONN_PARAM_REQ
                {
                    let mut reply = [0u8; 14];
                    reply[..10].copy_from_slice(&bytes[4..14]);
                    // Fire-and-forget `send_cmd` (NOT `send_cmd_wait_event`!): waiting synchronously
                    // on RX_CHANNEL would drop concurrent inbound ATT/ACL packets during service discovery!
                    let _ = self
                        .transport
                        .send_cmd(HCI_LE_REMOTE_CONN_PARAM_REQ_REPLY, &reply)
                        .await;
                    let int_min = u16::from_le_bytes([bytes[6], bytes[7]]);
                    let int_max = u16::from_le_bytes([bytes[8], bytes[9]]);
                    log_println!(
                        "[BT] accepted LE conn params interval={}..{} (*1.25ms)",
                        int_min,
                        int_max
                    );
                }
                self.handle_link_event(&pkt).await;
                self.handle_security_event(bytes).await;
                self.pending_events.pop_front()
            }
        }
    }

    /// The connection is over: forget everything that was about it.
    fn end_session(&mut self) {
        self.l2cap.reset();
        self.gatt.reset_connection();
        self.link.reset_session();
        self.acl_in_flight = 0;
        self.acl_data_len = self.hw_acl_data_len;
                let _ = self.transport.take_acl_completed();
        self.smp.disconnected();
        self.security_request_due = false;
        self.security_asked = false;
        self.ancs.reset();
        self.ams.reset();
        self.tune_todo = 0;
        self.tune_inflight = 0;
        self.tune_started = false;
        self.fast_asked = false;
        self.busy_seen = false;
        self.rest_asked = false;
        self.plain_due = false;
        self.long_asked = false;
        self.long_refused = false;
        self.sync_bulk();
    }

    // ------------------------------------------------------------------------------------
    // The link's facts, and making it fast
    // ------------------------------------------------------------------------------------

    /// A connection has begun: note what it began with.
    fn begin_link_facts(&mut self) {
        let credits = self.acl_max_pkts;
        let (interval, latency, timeout) = self.conn_params;
        let facts = self.link.speed.facts_mut();
        facts.interval = interval;
        facts.latency = latency;
        facts.timeout = timeout;
        facts.credits = credits;
        self.tune_todo = 0;
        self.tune_inflight = 0;
        self.tune_started = false;
        self.fast_asked = false;
        self.busy_seen = false;
        self.busy_until_ms = 0;
        self.rest_asked = false;
        self.rest_refused = false;
        self.plain_due = false;
        self.rest_due_ms = uptime_ms() + REST_AFTER_MS;
        self.bulk_pressure = 0;
        self.sync_bulk();
        self.log_link_facts("connected");
    }

    /// One line with everything that decides how fast the link is.
    fn log_link_facts(&mut self, why: &str) {
        let mtu = self.gatt.mtu();
        let facts = self.link.speed.facts_mut();
        facts.mtu = mtu;
        let facts = *facts;
        let quarter_us = facts.interval as u32 * 125;
        log_println!(
            "[BLE] mtu={} interval={}.{:02}ms latency={} timeout={}ms tx_octets={} tx_time={}us rx_octets={} rx_time={}us phy={}/{} credits={} ({})",
            facts.mtu,
            quarter_us / 100,
            quarter_us % 100,
            facts.latency,
            facts.timeout as u32 * 10,
            facts.tx_octets,
            facts.tx_time,
            facts.rx_octets,
            facts.rx_time,
            phy_name(facts.tx_phy),
            phy_name(facts.rx_phy),
            facts.credits,
            why
        );
    }

    /// Tell the bulk queue whether there is a phone to send to.
    fn sync_bulk(&self) {
        bulk::set_link(self.is_notifications_enabled(), self.gatt.mtu());
    }

    /// The phone has subscribed, so it has finished finding its way around: now ask the
    /// controller for what makes the link fast.
    fn begin_tuning(&mut self) {
        if self.tune_started {
            return;
        }
        self.tune_started = true;
        self.tune_todo = 0;
        if self.can_2m {
            self.tune_todo |= TUNE_READ_PHY;
            if PREFER_2M {
                self.tune_todo |= TUNE_PHY;
            }
        }
        if self.can_long_packets && self.link.speed.facts().tx_octets < LONG_PACKET_OCTETS {
            self.tune_todo |= TUNE_DATA_LENGTH;
        }
    }

    /// Send the next thing to ask the controller, if the last has been answered.
    async fn advance_tuning(&mut self) {
        let Some(handle) = self.conn_handle else {
            return;
        };
        if self.tune_inflight != 0 {
            if uptime_ms().saturating_sub(self.tune_sent_ms) < TUNE_ANSWER_MS {
                return;
            }
            log_println!("[BLE] controller never answered 0x{:04X}", self.tune_inflight);
            self.tune_inflight = 0;
        }
        let h = handle.to_le_bytes();
        let mut params = [0u8; 7];
        let (step, opcode, len) = if self.tune_todo & TUNE_READ_PHY != 0 {
            params[..2].copy_from_slice(&h);
            (TUNE_READ_PHY, HCI_LE_READ_PHY, 2)
        } else if self.tune_todo & TUNE_DATA_LENGTH != 0 {
            // LE Set Data Length: handle, most bytes in a packet, most time for one.
            params[..2].copy_from_slice(&h);
            params[2..4].copy_from_slice(&LONG_PACKET_OCTETS.to_le_bytes());
            params[4..6].copy_from_slice(&LONG_PACKET_TIME_US.to_le_bytes());
            (TUNE_DATA_LENGTH, HCI_LE_SET_DATA_LENGTH, 6)
        } else if self.tune_todo & TUNE_PHY != 0 {
            // LE Set PHY: handle, a preference each way, 2M to send and 2M to receive, no
            // preference about long-range coding.
            params[..2].copy_from_slice(&h);
            params[2] = 0x00;
            params[3] = 0x02;
            params[4] = 0x02;
            (TUNE_PHY, HCI_LE_SET_PHY, 7)
        } else {
            return;
        };
        self.tune_todo &= !step;
        if step == TUNE_PHY && self.link.speed.facts().tx_phy == 2 && self.link.speed.facts().rx_phy == 2 {
            // The phone got there first.
            return;
        }
        // Not waited for here: the answer comes back through the same queue as the phone's
        // packets, and is picked up in `handle_link_event`.
        if self.transport.send_cmd(opcode, &params[..len]).await.is_ok() {
            self.tune_inflight = opcode;
            self.tune_sent_ms = uptime_ms();
        } else {
            log_println!("[BLE] could not send 0x{:04X} to the controller", opcode);
        }
    }

    /// Controller events about the connection's speed: answers to what was asked, and changes
    /// the phone made by itself. Each change is logged with all the facts.
    async fn handle_link_event(&mut self, pkt: &H4Packet) {
        let bytes = pkt.as_slice();
        if bytes.len() < 4 {
            return;
        }
        if let Some((on, _)) = self.sleep_asked
            && let Some(p) = pkt.command_complete_params(HCI_VS_SLEEP_SETTING)
        {
            self.sleep_asked = None;
            let taken = p.first() == Some(&HCI_STATUS_SUCCESS);
            // Told what it was already: it was only to see whether it answers.
            let news = !taken || self.controller_sleeps != on;
            if taken {
                self.controller_sleeps = on;
            }
            self.sleep_refused |= on && !taken;
            // Its memory is written again only once it has said it stays awake.
            if taken != on {
                crate::hci::controller_may_sleep(self.controller_sleeps);
            }
            if news {
                log_println!(
                    "[PWR] radio: the controller {} between its events: {}",
                    if on { "may sleep" } else { "stays awake" },
                    if taken { "taken" } else { "REFUSED" }
                );
            }
            return;
        }
        if self.tune_inflight != 0 {
            let opcode = self.tune_inflight;
            let answered = if let Some(p) = pkt.command_complete_params(opcode) {
                let status = p.first().copied().unwrap_or(0xFF);
                if opcode == HCI_LE_READ_PHY && status == HCI_STATUS_SUCCESS && p.len() >= 5 {
                    let facts = self.link.speed.facts_mut();
                    facts.tx_phy = p[3];
                    facts.rx_phy = p[4];
                    self.log_link_facts("phy read");
                } else if status != HCI_STATUS_SUCCESS {
                    log_println!("[BLE] controller refused 0x{:04X}: status 0x{:02X}", opcode, status);
                }
                true
            } else if let Some(status) = pkt.command_status(opcode) {
                if status != HCI_STATUS_SUCCESS {
                    log_println!("[BLE] controller refused 0x{:04X}: status 0x{:02X}", opcode, status);
                }
                true
            } else {
                false
            };
            if answered {
                self.tune_inflight = 0;
                self.advance_tuning().await;
                return;
            }
        }
        if bytes[1] != EVT_LE_META {
            return;
        }
        let word = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        match bytes[3] {
            LE_SUBEVT_DATA_LENGTH_CHANGE if bytes.len() >= 14 => {
                let facts = self.link.speed.facts_mut();
                facts.tx_octets = word(6);
                facts.tx_time = word(8);
                facts.rx_octets = word(10);
                facts.rx_time = word(12);
                self.log_link_facts("packet length");
            }
            LE_SUBEVT_PHY_UPDATE_COMPLETE if bytes.len() >= 9 => {
                if bytes[4] == HCI_STATUS_SUCCESS {
                    let facts = self.link.speed.facts_mut();
                    facts.tx_phy = bytes[7];
                    facts.rx_phy = bytes[8];
                    self.log_link_facts("radio speed");
                } else {
                    log_println!("[BLE] radio speed change failed: status 0x{:02X}", bytes[4]);
                }
            }
            LE_SUBEVT_CONNECTION_UPDATE_COMPLETE if bytes.len() >= 13 => {
                if bytes[4] == HCI_STATUS_SUCCESS {
                    let facts = self.link.speed.facts_mut();
                    facts.interval = word(7);
                    facts.latency = word(9);
                    facts.timeout = word(11);
                    self.log_link_facts("interval");
                } else {
                    log_println!("[BLE] interval change failed: status 0x{:02X}", bytes[4]);
                }
            }
            _ => {}
        }
    }

    /// Ask the phone for a connection interval, the way an accessory may: a Connection
    /// Parameter Update Request on the signalling channel. The phone decides; its answer and
    /// the change itself are both logged when they come.
    async fn ask_interval(&mut self, handle: u16, range: (u16, u16), latency: u16) {
        self.signal_id = self.signal_id.wrapping_add(1).max(1);
        let mut pdu = [0u8; 12];
        pdu[0] = 0x12;
        pdu[1] = self.signal_id;
        pdu[2..4].copy_from_slice(&8u16.to_le_bytes());
        pdu[4..6].copy_from_slice(&range.0.to_le_bytes());
        pdu[6..8].copy_from_slice(&range.1.to_le_bytes());
        pdu[8..10].copy_from_slice(&latency.to_le_bytes());
        pdu[10..12].copy_from_slice(&INTERVAL_TIMEOUT.to_le_bytes());
        let sent = self.send_l2cap_pdu(handle, L2CAP_CID_LE_SIGNALING, &pdu).await.is_ok();
        log_println!(
            "[BLE] asked the phone for interval {}..{} (*1.25ms), {} events may be skipped, timeout {}ms {}",
            range.0,
            range.1,
            latency,
            INTERVAL_TIMEOUT as u32 * 10,
            if sent { "sent" } else { "NOT sent" }
        );
    }

    /// Go to the fast interval when a long transfer starts, and back a while after it ends.
    async fn manage_interval(&mut self, handle: u16) {
        let now = uptime_ms();
        if self.link.speed.take_wants_fast() || self.bulk_pressure >= 2 {
            self.busy_until_ms = now + BUSY_HOLD_MS;
            self.busy_seen = true;
        }
        let busy = self.busy_seen && now < self.busy_until_ms;
        let quiet_long_enough = now >= self.rest_due_ms;
        match next_ask(busy, self.fast_asked, self.rest_asked, self.rest_refused, self.plain_due, quiet_long_enough) {
            Some(Ask::Fast) => {
                self.fast_asked = true;
                self.rest_asked = false;
                self.plain_due = false;
                if self.link.speed.facts().interval != FAST_INTERVAL.0 || self.link.speed.facts().latency != 0 {
                    self.ask_interval(handle, FAST_INTERVAL, 0).await;
                }
            }
            Some(Ask::Rest) => {
                self.fast_asked = false;
                self.busy_seen = false;
                self.rest_asked = true;
                self.long_asked = self.long_rest && !self.long_refused;
                self.ask_interval(handle, RELAXED_INTERVAL, if self.long_asked { LONG_REST_LATENCY } else { REST_LATENCY }).await;
                self.rest_request = self.signal_id;
            }
            Some(Ask::Relaxed) => {
                self.fast_asked = false;
                self.busy_seen = false;
                self.plain_due = false;
                self.ask_interval(handle, RELAXED_INTERVAL, 0).await;
            }
            None => {}
        }
    }

    /// Whether [`Self::pump_link_work`] has something to do right now.
    fn link_work_due(&self) -> bool {
        if !self.is_notifications_enabled() {
            return false;
        }
        let now = uptime_ms();
        (self.tune_started && self.tune_inflight == 0 && self.tune_todo != 0)
            || (self.tune_inflight != 0 && now.saturating_sub(self.tune_sent_ms) >= TUNE_ANSWER_MS)
            || self.link.speed.wants_fast()
            || (self.fast_asked && now >= self.busy_until_ms)
            || (self.plain_due && !self.fast_asked)
            || (!self.fast_asked && !self.rest_asked && !self.rest_refused && now >= self.rest_due_ms)
            || (!bulk::paused() && bulk::waiting() > 0)
    }

    /// Wait for the next packet from the controller, or until there is bulk data to send or
    /// the link needs attention, whichever is first; a packet wins when both are there. Sends
    /// nothing and changes nothing, so it can be raced against other things and dropped at
    /// any time. A packet goes to [`Self::handle_rx_packet`]; for [`LinkWake::Work`] call
    /// [`Self::pump_link_work`].
    pub async fn wait_rx_or_link_work(&mut self) -> LinkWake {
        self.sync_bulk();
        // What to wait for besides a packet, decided before the wait begins.
        let wait = if !self.is_notifications_enabled() {
            // Nobody to send to. Packets from the phone are what changes that.
            WorkWait::Never
        } else if self.link_work_due() {
            WorkWait::Now
        } else if bulk::paused() {
            WorkWait::Timer(250)
        } else if self.tune_inflight != 0 {
            WorkWait::FrameOrTimer((self.tune_sent_ms + TUNE_ANSWER_MS).saturating_sub(uptime_ms()).max(1))
        } else if self.fast_asked {
            WorkWait::FrameOrTimer(self.busy_until_ms.saturating_sub(uptime_ms()).max(1))
        } else if !self.rest_asked && !self.rest_refused {
            WorkWait::FrameOrTimer(self.rest_due_ms.saturating_sub(uptime_ms()).max(1))
        } else {
            WorkWait::Frame
        };
        match select(self.transport.recv_h4(), wait.wait()).await {
            Either::First(pkt) => LinkWake::Packet(pkt),
            Either::Second(()) => LinkWake::Work,
        }
    }

    /// Send a few waiting bulk notifications from the bulk queue, and look after the connection's speed. Returns after at most [`BULK_BURST`]
    /// notifications, or sooner if the phone has sent something, so that packets from the
    /// phone and dashboard traffic always go first.
    pub async fn pump_link_work(&mut self) {
        self.sync_bulk();
        let Some(handle) = self.conn_handle else {
            return;
        };
        if !self.gatt.notifications_enabled() {
            return;
        }
        if self.tune_started {
            self.advance_tuning().await;
        }
        if !bulk::paused() {
            if bulk::waiting() >= bulk::QUEUE_DEPTH / 2 {
                self.bulk_pressure = self.bulk_pressure.saturating_add(1);
            } else {
                self.bulk_pressure = 0;
            }
            let mut frame = [0u8; MAX_LINK_REPLY_BYTES];
            for _ in 0..BULK_BURST {
                let Some(next) = bulk::take() else {
                    break;
                };
                let seq = self.link.next_sequence();
                let len = rnlink::encode_data_frame(seq, next.business(), false, next.payload(), &mut frame).unwrap_or(0);
                if len == 0 {
                    continue;
                }
                if self.send_notify(handle, &frame[..len]).await.is_err() {
                    break;
                }
                if self.transport.has_rx() {
                    break;
                }
            }
        }
        self.manage_interval(handle).await;
    }

    /// Ask for phone notifications, or stop. The first time, the phone asks its owner whether
    /// to pair; after that it encrypts the link by itself whenever it connects.
    pub async fn set_phone_notifications(&mut self, wanted: bool) {
        if self.notifications_wanted == wanted && (!wanted || self.ancs.is_ready()) {
            return;
        }
        self.notifications_wanted = wanted;
        if !wanted {
            self.ancs.stop();
            return;
        }
        if let Some(handle) = self.conn_handle {
            if self.smp.is_encrypted() {
                self.ancs.start();
                self.pump_ancs(handle).await;
            } else {
                self.secure_link(handle).await;
            }
        }
    }

    /// Which notifications the glasses keep: those are followed on the phone.
    pub fn follow_notifications(&mut self, kept: ancs::Kept) {
        self.kept_notifications = kept;
    }

    /// Press a button of one of the phone's notifications, or with None ask who it is from, for a
    /// reply. False if the phone cannot be told.
    pub async fn press_notification(&mut self, uid: u32, positive: Option<bool>) -> bool {
        let told = match positive {
            Some(positive) => self.ancs.press(uid, positive),
            None => self.ancs.ask_sender(uid),
        };
        if let Some(handle) = self.conn_handle {
            self.pump_ancs(handle).await;
        }
        told
    }

    /// Ask to be told what the phone plays, or stop. `keep` is for something chosen to stay: it
    /// has the phone pair if it never has, as notifications do. Without it (a dashboard being
    /// tried out) only a link that is encrypted already is used.
    pub async fn set_now_playing(&mut self, wanted: bool, keep: bool) {
        if self.ams.is_wanted() == wanted && self.music_bond == keep {
            return;
        }
        self.music_bond = keep;
        self.ams.want(wanted);
        let Some(handle) = self.conn_handle else { return };
        if self.smp.is_encrypted() {
            self.ams.start();
            self.pump_ancs(handle).await;
        } else if keep {
            self.secure_link(handle).await;
        }
    }

    /// What the phone plays, if that has changed since this was last asked and no more is
    /// waiting to be read: a new track comes as several reports, and is shown once.
    pub fn take_now_playing(&mut self) -> Option<&NowPlaying> {
        if self.transport.has_rx() { None } else { self.ams.take_changed() }
    }

    /// Whether the phone reports what it plays.
    pub fn now_playing_ready(&self) -> bool {
        self.ams.is_ready()
    }

    /// Send a command to what the phone plays, some times over. One the player does not know
    /// goes nowhere.
    pub async fn command_music(&mut self, command: Command, times: u8) {
        for _ in 0..times {
            self.ams.command(command);
        }
        if let Some(handle) = self.conn_handle {
            self.pump_ancs(handle).await;
        }
    }

    /// Whether anything is wanted that a phone gives only to glasses it has a bond with.
    fn wants_bond(&self) -> bool {
        self.notifications_wanted || self.music_bond
    }

    /// Whether the phone's notifications are arriving.
    pub fn phone_notifications_ready(&self) -> bool {
        self.ancs.is_ready()
    }

    /// Have the phone encrypt the link, pairing first if it has no bond.
    async fn secure_link(&mut self, handle: u16) {
        // Once a connection. A second request reaches the phone while it is still asking its
        // owner about the first; it then pairs twice, and the second pairing, which finds the
        // random numbers used up, has to be refused. The phone answers that by forgetting the
        // bond and hanging up.
        if self.security_asked {
            return;
        }
        if self.smp.wants_random() {
            // Pairing needs random numbers; the controller makes them, eight bytes a command.
            // The phone is only asked once they are all here: it answers at once, and a pairing
            // request that finds none would have to be refused.
            if !self.security_request_due {
                self.security_request_due = true;
                let _ = self.transport.send_cmd(HCI_LE_RAND, &[]).await;
                log_println!("[BT] fetching random numbers before asking the phone to secure the link");
            }
            return;
        }
        self.security_request_due = false;
        self.security_asked = true;
        let request = self.smp.security_request();
        let _ = self.send_l2cap_pdu(handle, L2CAP_CID_SMP, &request).await;
        log_println!("[BT] asked the phone to secure the link");
    }

    /// Send the next request of the two clients, if one has any. The link has room for one
    /// request at a time, whoever asks: neither asks while the other awaits an answer.
    async fn pump_ancs(&mut self, handle: u16) {
        let mut request = [0u8; 32];
        if self.ancs.is_waiting() || self.ams.is_waiting() {
            return;
        }
        let mut len = self.ancs.next_request(&mut request);
        if len == 0 {
            len = self.ams.next_request(&mut request);
        }
        if len > 0 {
            let sent = self.send_l2cap_pdu(handle, L2CAP_CID_ATT, &request[..len]).await.is_ok();
            log_println!("[BT] notifications: asked the phone 0x{:02X} ({} bytes) {}", request[0], len, if sent { "sent" } else { "NOT sent" });
        }
    }

    /// Controller events that belong to pairing and encryption.
    async fn handle_security_event(&mut self, bytes: &[u8]) {
        if bytes.len() < 3 {
            return;
        }
        match bytes[1] {
            EVT_COMMAND_COMPLETE if bytes.len() >= 15 && bytes[4..6] == HCI_LE_RAND.to_le_bytes() && bytes[6] == HCI_STATUS_SUCCESS => {
                self.smp.add_random(&bytes[7..15]);
                if self.smp.wants_random() {
                    let _ = self.transport.send_cmd(HCI_LE_RAND, &[]).await;
                } else if self.security_request_due {
                    if let Some(handle) = self.conn_handle {
                        self.secure_link(handle).await;
                    }
                }
            }
            EVT_LE_META if bytes.len() >= 16 && bytes[3] == LE_SUBEVT_LONG_TERM_KEY_REQUEST => {
                let mut rand = [0u8; 8];
                rand.copy_from_slice(&bytes[6..14]);
                let ediv = u16::from_le_bytes([bytes[14], bytes[15]]);
                // Fire-and-forget, like the connection parameter reply above.
                log_println!("[BT] the phone asks for the key of bond {} ({})", ediv, if ediv == 0 { "this pairing" } else { "an earlier one" });
                match self.smp.key_requested(ediv, &rand) {
                    KeyReply::Key(key) => {
                        let mut reply = [0u8; 18];
                        reply[..2].copy_from_slice(&bytes[4..6]);
                        reply[2..].copy_from_slice(&key);
                        let _ = self.transport.send_cmd(HCI_LE_LONG_TERM_KEY_REQUEST_REPLY, &reply).await;
                    }
                    KeyReply::None => {
                        let _ = self
                            .transport
                            .send_cmd(HCI_LE_LONG_TERM_KEY_REQUEST_NEGATIVE_REPLY, &bytes[4..6])
                            .await;
                        log_println!("[BT] the phone asked for a key the glasses do not have");
                    }
                }
            }
            EVT_ENCRYPTION_CHANGE | EVT_ENCRYPTION_KEY_REFRESH_COMPLETE if bytes.len() >= 6 => {
                let handle = u16::from_le_bytes([bytes[4], bytes[5]]) & 0x0FFF;
                let on = bytes[3] == HCI_STATUS_SUCCESS && (bytes[1] != EVT_ENCRYPTION_CHANGE || bytes.get(6).copied().unwrap_or(0) != 0);
                log_println!("[BT] link encryption {} (status=0x{:02X}) at {} ms", if on { "on" } else { "off" }, bytes[3], uptime_ms());
                let bond = self.smp.encryption_changed(on);
                if !bond.is_empty() {
                    // The glasses learn that encryption is on a moment before the phone does.
                    // An iPhone handed its key in that moment takes the pairing to have failed
                    // ("the link is not encrypted"), throws the key away and hangs up. So the
                    // phone is given several connection intervals to catch up.
                    #[cfg(target_os = "none")]
                    Timer::after(Duration::from_millis(KEY_HANDOVER_DELAY_MS)).await;
                }
                let mut keys = 0;
                for pdu in bond.iter() {
                    let sent = self.send_l2cap_pdu(handle, L2CAP_CID_SMP, pdu).await.is_ok();
                    log_println!("[BT] pairing: key part 0x{:02X} {}", pdu[0], if sent { "sent" } else { "NOT sent" });
                    keys += 1;
                }
                if keys == 0 {
                    log_println!("[BT] pairing: no key to hand over");
                }
                if on {
                    if self.notifications_wanted {
                        self.ancs.start();
                    }
                    // Only if it is wanted.
                    self.ams.start();
                    self.pump_ancs(handle).await;
                }
                if on && self.smp.wants_random() && !self.security_request_due {
                    // A pairing used the numbers up. Fetch more now, so that if the phone
                    // decides to pair again on this connection it can be answered.
                    let _ = self.transport.send_cmd(HCI_LE_RAND, &[]).await;
                }
            }
            _ => {}
        }
    }

    /// Drive one step of the full BLE Peripheral stack (HCI events, L2CAP reassembly,
    /// ATT/GATT server responses, OpenRayneo guest authentication, `0xF3` diagnostics,
    /// `0x09` read-only OTA preflight, and auto re-advertising after disconnect).
    ///
    /// Returns `Some(BleAppEvent)` when a connection lifecycle change, guest registration,
    /// diagnostic query, trial-end request, or application RNLink message occurs; returns
    /// `None` for purely internal protocol traffic (ATT discovery, MTU exchange, ACL fragments).
    ///
    /// Note: For racing inbound BLE packets against an outbound glasses->phone notification
    /// channel inside `embassy_futures::select`, use the cancel-safe split
    /// [`Self::wait_rx_packet`] -> [`Self::handle_rx_packet`] -> [`Self::pop_pending_event`].
    pub async fn poll_ble_step(
        &mut self,
        responder: &mut impl DiagProvider,
    ) -> Option<BleAppEvent> {
        if let Some(ev) = self.pop_pending_event() {
            return Some(ev);
        }

        let pkt = self.wait_rx_packet().await;
        self.handle_rx_packet(pkt, responder).await
    }

    async fn resume_advertising_after_disconnect(&mut self) {
        // Re-run full advertising setup on disconnect so BES1700 silicon always resumes ADV,
        // retrying transient 0x0C (Command Disallowed) / TxTimeout / Timeout up to 3 attempts.
        for attempt in 1..=RE_ADV_MAX_ATTEMPTS {
            if attempt > 1 {
                // It refuses new settings for as long as it is advertising, whatever is believed here.
                let _ = self.transport.send_cmd_wait_event(HCI_LE_SET_ADVERTISING_ENABLE, &[0x00], CMD_TIMEOUT).await;
            }
            match self.start_advertising(DEFAULT_DEVICE_NAME).await {
                Ok(true) => {
                    self.state = BtState::Advertising;
                    if let Some(info) = self.info.as_mut() {
                        info.ble_advertising = true;
                    }
                    if attempt > 1 {
                        log_println!(
                            "[BT] BLE re-advertising resumed (attempt {}/{})",
                            attempt,
                            RE_ADV_MAX_ATTEMPTS
                        );
                    } else {
                        log_println!("[BT] BLE re-advertising resumed");
                    }
                    return;
                }
                Ok(false) => {
                    if let Some(info) = self.info.as_mut() {
                        info.ble_advertising = false;
                    }
                    log_println!(
                        "[BT] BLE re-advertising unsupported by controller (attempt {}/{})",
                        attempt,
                        RE_ADV_MAX_ATTEMPTS
                    );
                    return;
                }
                Err(err) => {
                    let retryable = is_transient_adv_error(err);
                    log_println!(
                        "[BT] BLE re-advertising failed (attempt {}/{}): {:?}",
                        attempt,
                        RE_ADV_MAX_ATTEMPTS,
                        err
                    );
                    if !retryable || attempt == RE_ADV_MAX_ATTEMPTS {
                        if let Some(info) = self.info.as_mut() {
                            info.ble_advertising = false;
                        }
                        log_println!("[BT] BLE re-advertising aborted: {:?}", err);
                        return;
                    }
                    #[cfg(not(all(test, not(target_arch = "arm"))))]
                    Timer::after(RE_ADV_RETRY_DELAY).await;
                }
            }
        }
    }

    async fn handle_acl_packet(
        &mut self,
        pkt: &H4Packet,
        responder: &mut impl DiagProvider,
    ) -> Option<BleAppEvent> {
        let Some(pdu) = self.l2cap.push_acl(pkt.as_slice()) else {
            return self.pending_events.pop_front();
        };

        match pdu.cid {
            L2CAP_CID_ATT if self.l2cap.payload(pdu).first().is_some_and(|op| ancs::is_client_pdu(*op)) => {
                // An answer to the notification client, or a notification from the phone.
                let mut reply = [0u8; 4];
                {
                    let payload = self.l2cap.payload(pdu);
                    // Notifications themselves (0x1B) are not logged: there are many.
                    if payload[0] != 0x1B {
                        log_println!(
                            "[BT] notifications: phone answered 0x{:02X} 0x{:02X} 0x{:02X}",
                            payload[0],
                            payload.get(1).copied().unwrap_or(0),
                            payload.get(4).copied().unwrap_or(0)
                        );
                    }
                }
                let (reply_len, notification) = {
                    let payload = self.l2cap.payload(pdu);
                    self.ams.on_pdu(payload, uptime_ms() as u32);
                    self.ancs.on_pdu(payload, &mut reply, self.kept_notifications)
                };
                if reply_len > 0 {
                    let _ = self.send_l2cap_pdu(pdu.conn_handle, L2CAP_CID_ATT, &reply[..reply_len]).await;
                }
                self.pump_ancs(pdu.conn_handle).await;
                if let Some(notification) = notification {
                    if self.pending_events.is_full() {
                        let _ = self.pending_events.pop_front();
                    }
                    let _ = self.pending_events.push_back(BleAppEvent::PhoneNotification(notification));
                }
                self.pending_events.pop_front()
            }
            L2CAP_CID_ATT => {
                let (action, att_resp) = {
                    let mut resp = [0u8; ATT_MAX_MTU as usize];
                    let payload = self.l2cap.payload(pdu);
                    let action = self.gatt.handle_att_pdu(payload, &mut resp);
                    (action, resp)
                };

                if action.response_len > 0 {
                    let _ = self
                        .send_l2cap_pdu(
                            pdu.conn_handle,
                            L2CAP_CID_ATT,
                            &att_resp[..action.response_len],
                        )
                        .await;
                }
                if action.mtu_updated {
                    log_println!("[BT] ATT MTU -> {}", self.gatt.mtu());
                    self.sync_bulk();
                    self.log_link_facts("mtu");
                }
                if action.cccd_updated {
                    log_println!("[BT] ATT CCCD -> notify={}", self.gatt.notifications_enabled());
                    self.sync_bulk();
                    if self.gatt.notifications_enabled() {
                        self.begin_tuning();
                        self.advance_tuning().await;
                    }
                }
                if action.rnlink_rx_ready {
                    self.drain_rnlink_frames(pdu.conn_handle, responder).await;
                }
                self.pending_events.pop_front()
            }
            L2CAP_CID_SMP => {
                let is_pairing_req = self.l2cap.payload(pdu).first().copied() == Some(0x01);
                if is_pairing_req && !self.wants_bond() {
                    // Nobody asked for notifications or music: stay unpaired ("Pairing Not Supported").
                    let _ = self
                        .send_l2cap_pdu(pdu.conn_handle, L2CAP_CID_SMP, &[0x05, 0x05])
                        .await;
                } else {
                    let (code, auth) = {
                        let payload = self.l2cap.payload(pdu);
                        let at = |i: usize| payload.get(i).copied().unwrap_or(0);
                        // A pairing request in full, or why the phone gave a pairing up.
                        if at(0) == 0x01 || at(0) == 0x05 {
                            log_println!(
                                "[BT] pairing: phone sent {:02X} {:02X} {:02X} {:02X} {:02X} {:02X} {:02X} at {} ms",
                                at(0), at(1), at(2), at(3), at(4), at(5), at(6),
                                uptime_ms()
                            );
                        }
                        (at(0), at(3))
                    };
                    let out = {
                        let payload = self.l2cap.payload(pdu);
                        self.smp.on_pdu(payload)
                    };
                    // Each pairing step, and how the glasses answered: 0x05 is a refusal, and
                    // the byte after it says why.
                    for reply in out.iter() {
                        log_println!(
                            "[BT] pairing: phone sent 0x{:02X} (auth 0x{:02X}), glasses answer 0x{:02X} 0x{:02X}",
                            code,
                            auth,
                            reply[0],
                            reply.get(1).copied().unwrap_or(0)
                        );
                    }
                    if out.is_empty() {
                        log_println!("[BT] pairing: phone sent 0x{:02X} 0x{:02X}, no answer due", code, auth);
                    }
                    for reply in out.iter() {
                        let _ = self.send_l2cap_pdu(pdu.conn_handle, L2CAP_CID_SMP, reply).await;
                    }
                }
                self.pending_events.pop_front()
            }
            L2CAP_CID_LE_SIGNALING => {
                // The phone's answer to a request for another interval: 0 is yes, 1 is no.
                let payload = self.l2cap.payload(pdu);
                if payload.len() >= 6 && payload[0] == 0x13 {
                    let result = u16::from_le_bytes([payload[4], payload[5]]);
                    log_println!(
                        "[BLE] the phone {} the interval asked for",
                        if result == 0 { "accepts" } else { "refuses" }
                    );
                    if result != 0 && self.rest_asked && self.long_asked && payload[1] == self.rest_request {
                        // Not that many: the usual number is asked for again.
                        self.long_refused = true;
                        self.long_asked = false;
                        self.rest_asked = false;
                    } else if result != 0 && self.rest_asked && payload[1] == self.rest_request {
                        // It will not let events be skipped: not asked again on this
                        // connection, and the plain relaxed interval is asked for in its place.
                        self.rest_asked = false;
                        self.rest_refused = true;
                        self.plain_due = true;
                    }
                }
                self.pending_events.pop_front()
            }
            _ => self.pending_events.pop_front(),
        }
    }

    async fn drain_rnlink_frames(
        &mut self,
        conn_handle: u16,
        responder: &mut impl DiagProvider,
    ) {
        let mut ack_buf = [0u8; 16];
        let mut reply_buf = [0u8; MAX_LINK_REPLY_BYTES];

        for _ in 0..8 {
            let step = {
                let mut payload_buf = [0u8; 512];
                match self.gatt.rx_decoder_mut().next_frame(&mut payload_buf) {
                    Ok(Some(frame)) => {
                        let out = self.link.handle_frame(
                            &frame,
                            self.gatt.mtu(),
                            responder,
                            &mut ack_buf,
                            &mut reply_buf,
                        );
                        Some((out.ack_len, out.reply_len, out.event))
                    }
                    Ok(None) => None,
                    Err(rnlink::RnLinkError::BufferTooSmall) => {
                        log_println!("[BT] dropped oversized RNLink frame (>512B payload)");
                        continue;
                    }
                    Err(_) => continue,
                }
            };

            let Some((ack_len, reply_len, app_ev)) = step else {
                break;
            };

            if self.gatt.notifications_enabled() {
                if ack_len > 0 {
                    let _ = self.send_notify(conn_handle, &ack_buf[..ack_len]).await;
                }
                if reply_len > 0 {
                    let _ = self.send_notify(conn_handle, &reply_buf[..reply_len]).await;
                }
            }

            if let Some(ev) = app_ev {
                if self.pending_events.is_full() && ev.as_command().is_some() {
                    let _ = self.pending_events.pop_front();
                }
                let _ = self.pending_events.push_back(ev);
            }

            // A storage read holds the processor for a few milliseconds and a copy is thousands
            // of them in a row: let the display, the sensors and the watchdog run in between.
            if self.link.take_breather() {
                embassy_futures::yield_now().await;
            }
        }
    }

    #[inline]
    fn sync_acl_credits(&mut self) {
        let completed = self.transport.take_acl_completed();
        if completed > 0 {
            self.acl_in_flight = self.acl_in_flight.saturating_sub(completed);
        }
    }

    #[inline]
    fn is_active_link_disconnected(&self, conn_handle: u16) -> bool {
        self.conn_handle == Some(conn_handle)
            && self.transport.disconnect_event_seq() != self.conn_disconnect_seq
    }

    async fn wait_for_acl_credit(&mut self, conn_handle: u16) -> Result<(), BtError> {
        let limit = self.acl_max_pkts.max(1);
        if self.is_active_link_disconnected(conn_handle) {
            return Err(BtError::InvalidPacket);
        }
        self.sync_acl_credits();
        if self.acl_in_flight < limit {
            return Ok(());
        }

        let deadline = Instant::now() + ACL_CREDIT_TIMEOUT;
        loop {
            if self.is_active_link_disconnected(conn_handle) {
                return Err(BtError::InvalidPacket);
            }
            self.sync_acl_credits();
            if self.acl_in_flight < limit {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                log_println!(
                    "[BT] ACL credit timeout (in_flight={} max={})",
                    self.acl_in_flight,
                    limit
                );
                return Err(BtError::TxTimeout);
            }
            // Reset signal BEFORE re-checking atomic counters to close the ISR wakeup race.
            self.transport.reset_acl_credit_signal();
            if self.is_active_link_disconnected(conn_handle) {
                return Err(BtError::InvalidPacket);
            }
            self.sync_acl_credits();
            if self.acl_in_flight < limit {
                return Ok(());
            }
            let remaining = deadline - now;
            let _ = select(
                self.transport.wait_acl_credit_signal(),
                Timer::after(remaining),
            )
            .await;
        }
    }

    async fn send_acl_fragment(
        &mut self,
        conn_handle: u16,
        pb_flag: u8,
        payload: &[u8],
    ) -> Result<(), BtError> {
        self.wait_for_acl_credit(conn_handle).await?;
        self.transport
            .send_acl(conn_handle, pb_flag, payload)
            .await?;
        self.acl_in_flight = self.acl_in_flight.saturating_add(1);
        self.sync_acl_credits();
        Ok(())
    }

    async fn send_l2cap_pdu(
        &mut self,
        conn_handle: u16,
        cid: u16,
        pdu: &[u8],
    ) -> Result<(), BtError> {
        let mut l2cap = [0u8; MAX_L2CAP_BUF];
        let total_len = gatt::encode_l2cap_pdu(cid, pdu, &mut l2cap)?;

        let frag_max = self.acl_data_len.clamp(27, MAX_H4_PACKET_SIZE - 5);
        let mut offset = 0usize;
        let mut first = true;
        while offset < total_len {
            let end = (offset + frag_max).min(total_len);
            let pb_flag = if first { 0 } else { 1 };
            self.send_acl_fragment(conn_handle, pb_flag, &l2cap[offset..end])
                .await?;
            offset = end;
            first = false;
        }
        Ok(())
    }

    /// Transmit raw bytes as ATT Handle Value Notification(s) (`0x1B` on handle `0x0014`),
    /// chunked to `MTU - 3` bytes, fragmented across HCI ACL packets, and paced by
    /// controller ACL buffer credits (`acl_in_flight` / `acl_max_pkts`).
    pub async fn send_notify(
        &mut self,
        conn_handle: u16,
        payload: &[u8],
    ) -> Result<(), BtError> {
        if payload.is_empty() {
            return Ok(());
        }
        let effective_mtu = self.gatt.mtu().clamp(ATT_MIN_MTU, ATT_MAX_MTU) as usize;
        let max_chunk = effective_mtu.saturating_sub(3).max(20);
        let handle_le = HANDLE_RNLINK_NOTIFY_VAL.to_le_bytes();

        let mut att_buf = [0u8; ATT_MAX_MTU as usize];
        att_buf[0] = ATT_OP_HANDLE_VALUE_NTF;
        att_buf[1] = handle_le[0];
        att_buf[2] = handle_le[1];

        let mut offset = 0usize;
        while offset < payload.len() {
            let end = (offset + max_chunk).min(payload.len());
            let chunk = &payload[offset..end];
            att_buf[3..3 + chunk.len()].copy_from_slice(chunk);
            self.send_l2cap_pdu(conn_handle, L2CAP_CID_ATT, &att_buf[..3 + chunk.len()])
                .await?;
            offset = end;
        }
        Ok(())
    }

    /// Encode and send an RNLink data frame over the active BLE notification channel.
    pub async fn send_rnlink_frame(
        &mut self,
        business: rnlink::Business,
        ack_required: bool,
        payload: &[u8],
    ) -> Result<(), BtError> {
        let Some(conn_handle) = self.conn_handle else {
            return Err(BtError::InvalidPacket);
        };
        if !self.gatt.notifications_enabled() {
            return Ok(());
        }
        let mut frame_buf = [0u8; MAX_LINK_REPLY_BYTES];
        let seq = self.link.next_sequence();
        let len = rnlink::encode_data_frame(seq, business, ack_required, payload, &mut frame_buf)
            .map_err(|_| BtError::InvalidPacket)?;
        self.send_notify(conn_handle, &frame_buf[..len]).await
    }

    /// Current controller lifecycle state.
    #[inline]
    pub const fn state(&self) -> BtState {
        self.state
    }

    /// Cached [`ControllerInfo`] populated by [`BtController::init`].
    #[inline]
    pub const fn info(&self) -> Option<ControllerInfo> {
        self.info
    }

    /// Radio firmware mode used during initialization.
    #[inline]
    pub const fn radio_mode(&self) -> RadioMode {
        self.radio_mode
    }

    /// Active LE connection handle when in [`BtState::Connected`].
    #[inline]
    pub const fn connection_handle(&self) -> Option<u16> {
        self.conn_handle
    }

    /// Currently negotiated ATT MTU (`23..=247`).
    #[inline]
    pub const fn gatt_mtu(&self) -> u16 {
        self.gatt.mtu()
    }

    /// Returns `true` when an LE link is active and the peer has enabled RNLink GATT
    /// notifications (`0x0015` CCCD bit 0).
    #[inline]
    pub const fn is_notifications_enabled(&self) -> bool {
        self.conn_handle.is_some() && self.gatt.notifications_enabled()
    }

    /// Alias for [`Self::is_notifications_enabled`] kept for backwards compatibility.
    #[inline]
    pub const fn is_notify_enabled(&self) -> bool {
        self.is_notifications_enabled()
    }

    /// Returns `true` when an LE link is active and the peer has completed OpenRayneo
    /// guest authentication (`0x10` cmd 17 -> 24 -> 25).
    #[inline]
    pub const fn is_registered(&self) -> bool {
        self.conn_handle.is_some() && self.link.is_registered()
    }

    /// Number of Host-to-Controller HCI ACL packets currently in flight awaiting
    /// `Number_Of_Completed_Packets` (`0x13`).
    #[inline]
    pub fn acl_in_flight(&self) -> u16 {
        self.acl_in_flight
            .saturating_sub(self.transport.pending_acl_completed())
    }

    /// Maximum concurrent Host-to-Controller HCI ACL packets supported by the controller.
    #[inline]
    pub const fn acl_max_pkts(&self) -> u16 {
        self.acl_max_pkts
    }

    /// Device identity MAC in MSB-first display order (factory NOR or `02:00:00:4E:52:01`).
    #[inline]
    pub const fn identity_mac(&self) -> [u8; 6] {
        self.identity_mac_display
    }

    /// Maximum controller HCI ACL payload bytes per fragment.
    #[inline]
    pub const fn acl_data_len(&self) -> usize {
        self.acl_data_len
    }

    /// Controller hardware HCI ACL buffer size discovered during init (`LE_READ_BUFFER_SIZE`).
    #[inline]
    pub const fn hw_acl_data_len(&self) -> usize {
        self.hw_acl_data_len
    }

    /// Borrow the underlying [`BtTransport`].
    #[inline]
    pub const fn transport(&self) -> &BtTransport {
        &self.transport
    }

    /// Mutably borrow the underlying [`BtTransport`] for raw HCI / ACL traffic.
    #[inline]
    pub fn transport_mut(&mut self) -> &mut BtTransport {
        &mut self.transport
    }

    fn process_inbound(&mut self, pkt: H4Packet) -> BtEvent {
        let bytes = pkt.as_slice();
        match pkt.packet_type() {
            Some(H4PacketType::Acl) => BtEvent::AclData(pkt),
            Some(H4PacketType::Event) if bytes.len() >= 3 => {
                let evt_code = bytes[1];
                if evt_code == EVT_LE_META && bytes.len() >= 7 {
                    let subevent = bytes[3];
                    let status = bytes[4];
                    if (subevent == LE_SUBEVT_CONNECTION_COMPLETE
                        || subevent == LE_SUBEVT_ENHANCED_CONNECTION_COMPLETE
                        || subevent == LE_SUBEVT_ENHANCED_CONNECTION_COMPLETE_V2)
                        && status == HCI_STATUS_SUCCESS
                    {
                        let handle = u16::from_le_bytes([bytes[5], bytes[6]]) & 0x0FFF;
                        // Role, then the phone's address type and address, in every variant.
                        if bytes.len() >= 15 {
                            let mut peer = [0u8; 6];
                            peer.copy_from_slice(&bytes[9..15]);
                            self.smp.connected(peer, bytes[8] & 1 == 1);
                        }
                        // Interval, latency and timeout follow the addresses: one address
                        // in the first form of this event, three in the later ones.
                        let at = if subevent == LE_SUBEVT_CONNECTION_COMPLETE { 15 } else { 27 };
                        self.conn_params = if bytes.len() >= at + 6 {
                            (
                                u16::from_le_bytes([bytes[at], bytes[at + 1]]),
                                u16::from_le_bytes([bytes[at + 2], bytes[at + 3]]),
                                u16::from_le_bytes([bytes[at + 4], bytes[at + 5]]),
                            )
                        } else {
                            (0, 0, 0)
                        };
                        self.conn_handle = Some(handle);
                        self.state = BtState::Connected;
                        self.acl_data_len = self.hw_acl_data_len;
                        return BtEvent::Connected { handle };
                    } else if subevent == LE_SUBEVT_DATA_LENGTH_CHANGE && bytes.len() >= 10 {
                        let tx_octets = u16::from_le_bytes([bytes[6], bytes[7]]) as usize;
                        if tx_octets >= 27 {
                            self.acl_data_len = tx_octets
                                .min(self.hw_acl_data_len)
                                .min(MAX_H4_PACKET_SIZE - 5);
                        }
                    }
                    if status != HCI_STATUS_SUCCESS
                        && matches!(subevent, LE_SUBEVT_CONNECTION_COMPLETE | LE_SUBEVT_ENHANCED_CONNECTION_COMPLETE | LE_SUBEVT_ENHANCED_CONNECTION_COMPLETE_V2)
                        && self.state == BtState::Advertising
                    {
                        // A connection that came to nothing: advertising ended with it.
                        self.state = BtState::ControllerReady;
                    }
                } else if evt_code == EVT_DISCONNECTION_COMPLETE && bytes.len() >= 7 {
                    let status = bytes[3];
                    if status == HCI_STATUS_SUCCESS {
                        let handle = u16::from_le_bytes([bytes[4], bytes[5]]) & 0x0FFF;
                        let reason = bytes[6];
                        if self.conn_handle == Some(handle) {
                            self.conn_handle = None;
                            self.state = BtState::ControllerReady;
                            self.acl_data_len = self.hw_acl_data_len;
                        }
                        return BtEvent::Disconnected { handle, reason };
                    }
                } else if evt_code == EVT_NUMBER_OF_COMPLETED_PACKETS && bytes.len() >= 4 {
                    let completed = count_completed_acl_packets(bytes).min(u16::MAX as u32) as u16;
                    self.acl_in_flight = self.acl_in_flight.saturating_sub(completed);
                }
                BtEvent::HciEvent(pkt)
            }
            _ => BtEvent::HciEvent(pkt),
        }
    }
}

/// Build the 32-byte parameter payload for `HCI_LE_SET_ADVERTISING_DATA` (`0x2008`):
/// `[total_len, Flags(0x06), Complete 16-bit Service UUID, Complete Local Name, 0...]`.
/// The slow pace: 417.5 ms, one of the intervals Apple's accessory guidelines name for an
/// accessory that has been advertising for more than 30 s (units of 0.625 ms).
const SLOW_ADV_INTERVAL: u16 = 668;

/// LE Set Advertising Parameters (0x2006): connectable, public address, all three channels,
/// anyone may scan and connect. Quick is 30 to 60 ms; slow is [`SLOW_ADV_INTERVAL`].
fn advertising_parameters(slow: bool) -> [u8; 15] {
    let (least, most) = if slow { (SLOW_ADV_INTERVAL, SLOW_ADV_INTERVAL) } else { (0x30, 0x60) };
    let mut params = [0u8; 15];
    params[0..2].copy_from_slice(&least.to_le_bytes());
    params[2..4].copy_from_slice(&most.to_le_bytes());
    params[13] = 0x07;
    params
}

pub fn build_advertising_data(service_uuid_16: u16, device_name: &str) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut pos = 1usize; // byte 0 is Advertising_Data_Length

    // 1. Flags: LE General Discoverable | BR/EDR Not Supported (3 bytes)
    out[pos] = 0x02;
    out[pos + 1] = 0x01;
    out[pos + 2] = 0x06;
    pos += 3;

    // 2. Complete List of 16-bit Service Class UUIDs (4 bytes)
    let uuid_le = service_uuid_16.to_le_bytes();
    out[pos] = 0x03;
    out[pos + 1] = 0x03;
    out[pos + 2] = uuid_le[0];
    out[pos + 3] = uuid_le[1];
    pos += 4;

    // 3. Complete (or Shortened if > remaining space) Local Name
    let remaining_for_name = 32usize.saturating_sub(pos + 2);
    let name_bytes = device_name.as_bytes();
    let copy_len = name_bytes.len().min(remaining_for_name);
    if copy_len > 0 {
        out[pos] = (copy_len + 1) as u8;
        out[pos + 1] = if copy_len == name_bytes.len() {
            0x09 // Complete Local Name
        } else {
            0x08 // Shortened Local Name
        };
        out[pos + 2..pos + 2 + copy_len].copy_from_slice(&name_bytes[..copy_len]);
        pos += 2 + copy_len;
    }

    out[0] = (pos - 1) as u8;
    out
}

/// Build the 32-byte parameter payload for `HCI_LE_SET_SCAN_RESPONSE_DATA` (`0x2009`),
/// exposing the RayNeo manufacturer-specific advertisement (`0x5716`) for companion discovery.
pub fn build_scan_response_data(identity_mac_display: [u8; 6]) -> [u8; 32] {
    let mut out = [0u8; 32];
    out[0] = 20; // Scan_Response_Data_Length
    out[1] = 0x13; // AD element length (19 bytes)
    out[2] = 0xFF; // Manufacturer Specific Data
    out[3] = 0x16; // Company ID 0x5716 (little-endian)
    out[4] = 0x57;
    out[5] = 0x06; // RayNeo iO model identifier
    out[6..12].copy_from_slice(&identity_mac_display);
    out[12] = 0x11; // Color | 0x10
    out[13] = 0x10; // State: unbound, new companions allowed
    // bytes 14..20: zero phone_id (unbound), byte 20: lens flag 0
    out
}

#[inline]
const fn is_unsupported_le(status: u8) -> bool {
    status == HCI_STATUS_UNKNOWN_COMMAND || status == HCI_STATUS_UNSUPPORTED_FEATURE
}

#[inline]
const fn is_transient_adv_error(err: BtError) -> bool {
    matches!(
        err,
        BtError::TxTimeout
            | BtError::Timeout
            | BtError::HciStatus {
                status: HCI_STATUS_COMMAND_DISALLOWED,
                ..
            }
    )
}

fn extract_status(pkt: &H4Packet, opcode: u16) -> Result<u8, BtError> {
    if let Some(params) = pkt.command_complete_params(opcode) {
        return params.first().copied().ok_or(BtError::MalformedEvent);
    }
    if let Some(status) = pkt.command_status(opcode) {
        return Ok(status);
    }
    Err(BtError::MalformedEvent)
}

fn expect_status(pkt: &H4Packet, opcode: u16) -> Result<(), BtError> {
    let status = extract_status(pkt, opcode)?;
    if status == HCI_STATUS_SUCCESS {
        Ok(())
    } else {
        Err(BtError::HciStatus { opcode, status })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hci::with_test_lock;
    use crate::link_service::DiagKind;
    use embassy_futures::block_on;
    use heapless::String;

    struct DummyDiag;

    impl DiagProvider for DummyDiag {
        fn write_boot_status_json(&mut self, _out: &mut String<384>) {}
        fn read_ram_log_chunk(&mut self, _from: u32, _buf: &mut [u8]) -> (usize, bool) {
            (0, false)
        }
        fn write_telemetry_json(&mut self, _out: &mut String<384>) {}
    }

    fn make_conn_complete(handle: u16) -> H4Packet {
        let h = handle.to_le_bytes();
        H4Packet::from_slice(&[
            H4PacketType::Event as u8,
            EVT_LE_META,
            0x13,
            LE_SUBEVT_CONNECTION_COMPLETE,
            HCI_STATUS_SUCCESS,
            h[0],
            h[1],
            0x01,
            0x00,
            0x11,
            0x22,
            0x33,
            0x44,
            0x55,
            0x66,
            0x06,
            0x00,
            0x00,
            0x00,
            0xC8,
            0x00,
            0x00,
        ])
        .expect("valid conn complete")
    }

    fn make_data_length_change(handle: u16, tx_octets: u16) -> H4Packet {
        let h = handle.to_le_bytes();
        let tx = tx_octets.to_le_bytes();
        H4Packet::from_slice(&[
            H4PacketType::Event as u8,
            EVT_LE_META,
            0x0B,
            LE_SUBEVT_DATA_LENGTH_CHANGE,
            h[0],
            h[1],
            tx[0],
            tx[1],
            0x48,
            0x08,
            tx[0],
            tx[1],
            0x48,
            0x08,
        ])
        .expect("valid data length change")
    }

    fn make_disconnect(handle: u16, reason: u8) -> H4Packet {
        let h = handle.to_le_bytes();
        H4Packet::from_slice(&[
            H4PacketType::Event as u8,
            EVT_DISCONNECTION_COMPLETE,
            0x04,
            HCI_STATUS_SUCCESS,
            h[0],
            h[1],
            reason,
        ])
        .expect("valid disconnect")
    }

    #[test]
    fn data_length_change_clamped_to_hw_buffer_and_reset_on_lifecycle() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            bt.hw_acl_data_len = 128;
            bt.acl_data_len = 128;

            let ev = bt.process_inbound(make_conn_complete(0x0040));
            assert!(matches!(ev, BtEvent::Connected { handle: 0x0040 }));
            assert_eq!(bt.acl_data_len(), 128);

            // Peer proposes 251 octets, but hardware buffer is 128 -> must clamp to 128.
            let _ = bt.process_inbound(make_data_length_change(0x0040, 251));
            assert_eq!(bt.acl_data_len(), 128);

            // Peer negotiates smaller 64 octets -> accepted.
            let _ = bt.process_inbound(make_data_length_change(0x0040, 64));
            assert_eq!(bt.acl_data_len(), 64);

            // Disconnect resets acl_data_len back to hw_acl_data_len.
            let disc = bt.process_inbound(make_disconnect(0x0040, 0x13));
            assert!(matches!(
                disc,
                BtEvent::Disconnected {
                    handle: 0x0040,
                    reason: 0x13
                }
            ));
            assert_eq!(bt.acl_data_len(), 128);

            // Lower again and verify new connect also resets back to hw_acl_data_len.
            let _ = bt.process_inbound(make_data_length_change(0x0040, 48));
            assert_eq!(bt.acl_data_len(), 48);
            let _ = bt.process_inbound(make_conn_complete(0x0041));
            assert_eq!(bt.acl_data_len(), 128);
        });
    }

    #[test]
    fn lifecycle_events_clear_stale_pending_events() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            bt.adv_capable = false;
            let mut diag = DummyDiag;

            // Fill pending_events to full 4-element capacity before Connect.
            for _ in 0..4 {
                bt.pending_events
                    .push_back(BleAppEvent::DiagRequest(DiagKind::LinkReport))
                    .expect("push stale event");
            }
            assert!(bt.pending_events.is_full());

            let ev = block_on(bt.handle_rx_packet(make_conn_complete(0x0040), &mut diag));
            assert_eq!(ev, Some(BleAppEvent::Connected { handle: 0x0040 }));
            assert_eq!(bt.pop_pending_event(), None);

            // Fill pending_events to full 4-element capacity before Disconnect.
            for _ in 0..4 {
                bt.pending_events
                    .push_back(BleAppEvent::DiagRequest(DiagKind::LiveTelemetry))
                    .expect("push stale event");
            }
            assert!(bt.pending_events.is_full());

            let ev = block_on(bt.handle_rx_packet(make_disconnect(0x0040, 0x08), &mut diag));
            assert_eq!(
                ev,
                Some(BleAppEvent::Disconnected {
                    handle: 0x0040,
                    reason: 0x08
                })
            );
            assert_eq!(bt.pop_pending_event(), None);
        });
    }

    fn le_meta(body: &[u8]) -> H4Packet {
        let mut bytes = std::vec![H4PacketType::Event as u8, EVT_LE_META, body.len() as u8];
        bytes.extend_from_slice(body);
        H4Packet::from_slice(&bytes).expect("valid event")
    }

    #[test]
    fn advertising_is_quick_at_first_and_slow_at_an_interval_iphones_look_for() {
        // Quick: exactly what was sent before there were two paces.
        assert_eq!(advertising_parameters(false), [0x30, 0x00, 0x60, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x07, 0]);
        // Slow: 417.5 ms, both ends, everything else the same.
        let slow = advertising_parameters(true);
        assert_eq!(&slow[..4], &[0x9C, 0x02, 0x9C, 0x02]);
        assert_eq!(slow[4..], advertising_parameters(false)[4..]);
        assert_eq!(u32::from(SLOW_ADV_INTERVAL) * 625, 417_500);
    }

    #[test]
    fn the_pace_is_only_changed_while_advertising_with_no_phone() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            assert_eq!(bt.advertising_pace(), None);
            assert!(!block_on(bt.pace_advertising(true)));
            bt.state = BtState::Advertising;
            assert_eq!(bt.advertising_pace(), Some(false));
            bt.conn_handle = Some(0x40);
            assert_eq!(bt.advertising_pace(), None);
            assert!(!block_on(bt.pace_advertising(true)));
            assert!(!bt.advertising_held());
        });
    }

    #[test]
    fn the_controller_sleeps_only_once_it_has_said_yes() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            bt.adv_capable = false;
            let mut diag = DummyDiag;
            let answer = |status: u8| {
                let mut pkt = H4Packet::empty();
                let bytes = [0x04, 0x0E, 0x04, 0x01, 0x77, 0xFC, status];
                pkt.data[..bytes.len()].copy_from_slice(&bytes);
                pkt.len = bytes.len();
                pkt
            };
            // Refused: nothing changes.
            bt.sleep_asked = Some((true, 0));
            let _ = block_on(bt.handle_rx_packet(answer(0x12), &mut diag));
            assert!(!bt.controller_sleeps());
            assert!(bt.sleep_asked.is_none());
            // Taken.
            bt.sleep_asked = Some((true, 0));
            let _ = block_on(bt.handle_rx_packet(answer(0x00), &mut diag));
            assert!(bt.controller_sleeps());
            // And back.
            bt.sleep_asked = Some((false, 0));
            let _ = block_on(bt.handle_rx_packet(answer(0x00), &mut diag));
            assert!(!bt.controller_sleeps());
            crate::hci::controller_may_sleep(false);
        });
    }

    use crate::hci::fake::{self, Answer};

    /// A controller that takes everything.
    fn willing(opcode: u16, _: &[u8]) -> Answer {
        Answer::Says(match opcode {
            HCI_READ_LOCAL_VERSION => std::vec![0, 13, 0x69, 0x35, 13, 0xB0, 0x02, 1, 0],
            HCI_LE_READ_BUFFER_SIZE => std::vec![0, 0x04, 0x01, 22],
            HCI_LE_READ_LOCAL_SUPPORTED_FEATURES => std::vec![0; 9],
            _ => std::vec![0],
        })
    }

    fn opcodes() -> std::vec::Vec<u16> {
        fake::sent().iter().map(|sent| sent.0).collect()
    }

    /// Connected, with the controller asleep between its events.
    fn connected_asleep() -> BtController {
        let mut bt = BtController::new(BtTransport::new_for_test());
        bt.adv_capable = true;
        bt.radio_up = true;
        bt.state = BtState::Advertising;
        fake::behave(willing);
        let mut diag = DummyDiag;
        let _ = block_on(bt.handle_rx_packet(make_conn_complete(0x0040), &mut diag));
        assert!(block_on(bt.ask_controller_sleep(true)));
        assert!(bt.may_be_asleep(), "from the asking on");
        let answer = block_on(bt.wait_rx_packet());
        let _ = block_on(bt.handle_rx_packet(answer, &mut diag));
        assert!(bt.controller_sleeps());
        let _ = fake::sent();
        bt
    }

    const ADVERTISING: [u16; 4] = [
        HCI_LE_SET_ADVERTISING_PARAMETERS,
        HCI_LE_SET_ADVERTISING_DATA,
        HCI_LE_SET_SCAN_RESPONSE_DATA,
        HCI_LE_SET_ADVERTISING_ENABLE,
    ];

    #[test]
    fn a_link_lost_asleep_wakes_the_controller_before_it_advertises() {
        with_test_lock(|| {
            let mut bt = connected_asleep();
            let mut diag = DummyDiag;
            let ev = block_on(bt.handle_rx_packet(make_disconnect(0x0040, 0x08), &mut diag));
            assert_eq!(ev, Some(BleAppEvent::Disconnected { handle: 0x0040, reason: 0x08 }));
            let sent = fake::sent();
            assert_eq!(sent[0], (HCI_VS_SLEEP_SETTING, std::vec![0x00, 0x01, 0xD0, 0x07, 0x32, 0x00, 0x00, 0x00]));
            assert_eq!(sent[1..].iter().map(|s| s.0).collect::<std::vec::Vec<_>>(), ADVERTISING);
            assert_eq!(sent[4].1, [1]);
            assert!(bt.advertising_confirmed() && !bt.may_be_asleep());
            assert!(!crate::hci::controller_may_be_asleep());
        });
    }

    #[test]
    fn an_answer_to_the_question_before_is_not_taken_for_this_one() {
        with_test_lock(|| {
            let mut bt = connected_asleep();
            bt.controller_sleeps = false;
            // Allowed to sleep, the answer still in the queue behind the end of the link.
            assert!(block_on(bt.ask_controller_sleep(true)));
            let _ = fake::sent();
            let mut diag = DummyDiag;
            let _ = block_on(bt.handle_rx_packet(make_disconnect(0x0040, 0x08), &mut diag));
            let asked = opcodes().iter().filter(|op| **op == HCI_VS_SLEEP_SETTING).count();
            assert_eq!(asked, 2);
            assert!(bt.advertising_confirmed() && !bt.may_be_asleep());
        });
    }

    #[test]
    fn a_controller_gone_silent_is_not_believed_to_advertise_and_its_memory_is_left_alone() {
        with_test_lock(|| {
            let mut bt = connected_asleep();
            fake::behave(|_, _| Answer::NotTaken);
            let mut diag = DummyDiag;
            let _ = block_on(bt.handle_rx_packet(make_disconnect(0x0040, 0x08), &mut diag));
            assert_eq!(opcodes(), [HCI_VS_SLEEP_SETTING; 3]);
            assert!(!bt.advertising_confirmed() && bt.may_be_asleep());
            assert!(crate::hci::controller_may_be_asleep());
            assert!(crate::hci::silence() >= crate::radio_watch::SILENT);
            // Starting it afresh gets no further than asking it to wake.
            assert_eq!(block_on(bt.restart_host()), (false, None));
            assert_eq!(opcodes(), [HCI_VS_SLEEP_SETTING; 3]);
            // It answers again: the same call brings it all back.
            fake::behave(willing);
            assert_eq!(block_on(bt.restart_host()), (true, None));
            let sent = opcodes();
            assert_eq!(sent[..2], [HCI_VS_SLEEP_SETTING, HCI_RESET]);
            assert_eq!(sent[sent.len() - 4..], ADVERTISING);
            assert!(bt.advertising_confirmed());
            assert_eq!(crate::hci::silence(), 0);
        });
    }

    #[test]
    fn starting_the_controller_afresh_ends_the_link_it_had_and_sends_nothing_new() {
        with_test_lock(|| {
            let mut bt = connected_asleep();
            bt.acl_in_flight = 3;
            assert_eq!(block_on(bt.restart_host()), (true, Some(0x0040)));
            assert_eq!((bt.acl_in_flight, bt.conn_handle), (0, None));
            let afresh = opcodes();
            // Word for word what a start sends after the radio's own part.
            let mut first = BtController::new(BtTransport::new_for_test());
            fake::behave(willing);
            assert!(block_on(first.init_with_firmware(None)).is_ok());
            assert_eq!(afresh[1..], opcodes());
        });
    }

    #[test]
    fn a_command_with_no_answer_counts_as_silence_and_any_word_ends_it() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            bt.adv_capable = true;
            bt.state = BtState::ControllerReady;
            fake::behave(|_, _| Answer::Silent);
            assert!(!block_on(bt.advertise_afresh()));
            assert_eq!(crate::hci::silence(), 1);
            assert!(!block_on(bt.advertise_afresh()));
            assert_eq!(crate::hci::silence(), 2);
            fake::behave(willing);
            assert!(block_on(bt.advertise_afresh()));
            assert_eq!(crate::hci::silence(), 0);
        });
    }

    #[test]
    fn advertising_afresh_stops_it_first_and_never_disturbs_a_link() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            bt.adv_capable = true;
            bt.state = BtState::Advertising;
            bt.adv_held = true;
            assert!(!bt.advertising_confirmed(), "stopped to change its pace");
            fake::behave(willing);
            assert!(block_on(bt.advertise_afresh()));
            let sent = fake::sent();
            assert_eq!(sent[0], (HCI_LE_SET_ADVERTISING_ENABLE, std::vec![0]));
            assert_eq!(sent.len(), 5);
            bt.conn_handle = Some(0x40);
            assert!(!block_on(bt.advertise_afresh()));
            bt.conn_handle = None;
            bt.link_off = true;
            assert!(!block_on(bt.advertise_afresh()));
            assert_eq!(opcodes(), []);
        });
    }

    #[test]
    fn a_link_put_away_asleep_is_brought_back_awake() {
        with_test_lock(|| {
            let mut bt = connected_asleep();
            bt.conn_handle = None;
            bt.link_off = true;
            bt.state = BtState::ControllerReady;
            assert!(block_on(bt.set_link_off(false)));
            assert_eq!(opcodes()[..2], [HCI_VS_SLEEP_SETTING, HCI_LE_SET_ADVERTISING_PARAMETERS]);
            assert!(bt.advertising_confirmed() && !bt.may_be_asleep());
        });
    }

    #[test]
    fn a_quiet_controller_is_asked_once_and_owes_the_answer() {
        with_test_lock(|| {
            let mut bt = connected_asleep();
            block_on(bt.probe());
            assert_eq!(opcodes(), [], "not while it may be asleep");
            bt.controller_sleeps = false;
            crate::hci::controller_may_sleep(false);
            bt.tune_inflight = HCI_LE_READ_PHY;
            fake::behave(|_, _| Answer::Silent);
            block_on(bt.probe());
            block_on(bt.probe());
            assert_eq!(opcodes(), [HCI_VS_SLEEP_SETTING]);
            assert!(bt.sleep_owed() && !bt.may_be_asleep());
        });
    }

    #[test]
    fn a_radio_that_never_started_is_not_sent_commands() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            fake::behave(willing);
            assert_eq!(block_on(bt.restart_host()), (false, None));
            assert!(!block_on(bt.advertise_afresh()));
            assert_eq!(opcodes(), []);
            assert!(bt.can_advertise() && !bt.advertising_confirmed());
        });
    }

    #[test]
    fn a_connection_that_came_to_nothing_is_the_end_of_advertising() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            bt.state = BtState::Advertising;
            assert!(bt.advertising_confirmed());
            let mut failed = make_conn_complete(0x0040);
            failed.data[4] = 0x3E;
            let _ = bt.process_inbound(failed);
            assert!(!bt.advertising_confirmed() && bt.conn_handle.is_none());
        });
    }

    #[test]
    fn a_question_about_sleep_left_unanswered_is_asked_again_and_counted() {
        with_test_lock(|| {
            let mut bt = connected_asleep();
            fake::behave(|_, _| Answer::Silent);
            for (at, asked, silence) in [(10_000, true, 0), (11_000, false, 0), (12_000, true, 1), (14_000, true, 2), (16_000, true, 3)] {
                TEST_MS.store(at, core::sync::atomic::Ordering::Relaxed);
                assert_eq!(block_on(bt.ask_controller_sleep(false)), asked, "at {at}");
                assert_eq!(crate::hci::silence(), silence, "at {at}");
                assert!(bt.may_be_asleep());
            }
            TEST_MS.store(0, core::sync::atomic::Ordering::Relaxed);
        });
    }

    #[test]
    fn the_links_facts_follow_what_the_controller_reports() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            bt.adv_capable = false;
            bt.acl_max_pkts = 6;
            let mut diag = DummyDiag;

            // The connection's own event says what it began with: interval 6, timeout 200.
            let ev = block_on(bt.handle_rx_packet(make_conn_complete(0x0040), &mut diag));
            assert_eq!(ev, Some(BleAppEvent::Connected { handle: 0x0040 }));
            let facts = *bt.link.speed.facts();
            assert_eq!((facts.interval, facts.latency, facts.timeout), (6, 0, 200));
            assert_eq!((facts.tx_octets, facts.rx_octets, facts.credits), (27, 27, 6));
            assert_eq!((facts.tx_phy, facts.rx_phy), (0, 0));

            // Long packets agreed.
            let _ = block_on(bt.handle_rx_packet(make_data_length_change(0x0040, 251), &mut diag));
            let facts = *bt.link.speed.facts();
            assert_eq!((facts.tx_octets, facts.tx_time, facts.rx_octets, facts.rx_time), (251, 2120, 251, 2120));
            assert_eq!(bt.acl_data_len(), 251);

            // The radio speed changed to 2M both ways.
            let _ = block_on(bt.handle_rx_packet(
                le_meta(&[LE_SUBEVT_PHY_UPDATE_COMPLETE, 0x00, 0x40, 0x00, 0x02, 0x02]),
                &mut diag,
            ));
            assert_eq!((bt.link.speed.facts().tx_phy, bt.link.speed.facts().rx_phy), (2, 2));

            // The phone moved the interval to 15 ms (12 units), timeout 6 s.
            let _ = block_on(bt.handle_rx_packet(
                le_meta(&[LE_SUBEVT_CONNECTION_UPDATE_COMPLETE, 0x00, 0x40, 0x00, 12, 0, 0, 0, 0x58, 0x02]),
                &mut diag,
            ));
            let facts = *bt.link.speed.facts();
            assert_eq!((facts.interval, facts.latency, facts.timeout), (12, 0, 600));

            // A change that failed changes nothing.
            let _ = block_on(bt.handle_rx_packet(
                le_meta(&[LE_SUBEVT_CONNECTION_UPDATE_COMPLETE, 0x1A, 0x40, 0x00, 99, 0, 0, 0, 0x58, 0x02]),
                &mut diag,
            ));
            assert_eq!(bt.link.speed.facts().interval, 12);

            // A new connection starts from nothing again.
            let _ = block_on(bt.handle_rx_packet(make_disconnect(0x0040, 0x13), &mut diag));
            let _ = block_on(bt.handle_rx_packet(make_conn_complete(0x0041), &mut diag));
            assert_eq!(bt.link.speed.facts().tx_octets, 27);
            assert_eq!(bt.link.speed.facts().tx_phy, 0);
        });
    }

    #[test]
    fn the_phone_is_asked_to_let_empty_events_be_skipped_once_quiet_and_never_again_after_a_no() {
        // A new connection: nothing until it has been quiet a while, then rest, once.
        assert_eq!(next_ask(false, false, false, false, false, false), None);
        assert_eq!(next_ask(false, false, false, false, false, true), Some(Ask::Rest));
        assert_eq!(next_ask(false, false, true, false, false, true), None);
        // A long transfer: fast, once; when it is over, rest again.
        assert_eq!(next_ask(true, false, true, false, false, true), Some(Ask::Fast));
        assert_eq!(next_ask(true, true, false, false, false, true), None);
        assert_eq!(next_ask(false, true, false, false, false, true), Some(Ask::Rest));
        // The phone said no: the plain relaxed interval in its place, and no asking again.
        assert_eq!(next_ask(false, false, false, true, true, true), Some(Ask::Relaxed));
        assert_eq!(next_ask(false, false, false, true, false, true), None);
        assert_eq!(next_ask(false, true, false, true, false, true), Some(Ask::Relaxed));
        // Apple's rules for an accessory, with the longest interval asked for.
        let longest_ms = RELAXED_INTERVAL.1 as u32 * 5 / 4;
        assert!(REST_LATENCY <= 30);
        assert!(longest_ms * (REST_LATENCY as u32 + 1) <= 2_000);
        assert!(longest_ms * (REST_LATENCY as u32 + 1) * 3 < INTERVAL_TIMEOUT as u32 * 10);
        assert!((200..=600).contains(&INTERVAL_TIMEOUT));
    }

    #[test]
    fn the_later_form_of_the_connection_event_is_read_past_its_extra_addresses() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            let mut body = std::vec![LE_SUBEVT_ENHANCED_CONNECTION_COMPLETE, 0x00, 0x40, 0x00, 0x01, 0x00];
            body.extend_from_slice(&[0x11; 6]); // the phone
            body.extend_from_slice(&[0x22; 6]); // the glasses' private address
            body.extend_from_slice(&[0x33; 6]); // the phone's private address
            body.extend_from_slice(&[24, 0, 0, 0, 72, 0, 0]); // 30 ms, no latency, 720 ms
            assert!(matches!(bt.process_inbound(le_meta(&body)), BtEvent::Connected { handle: 0x0040 }));
            assert_eq!(bt.conn_params, (24, 0, 72));
        });
    }

    #[test]
    fn the_controller_is_only_asked_for_what_it_said_it_can_do() {
        with_test_lock(|| {
            let mut bt = BtController::new(BtTransport::new_for_test());
            // Nothing known about the controller: nothing is asked.
            bt.begin_tuning();
            assert_eq!(bt.tune_todo, 0);

            let mut bt = BtController::new(BtTransport::new_for_test());
            bt.can_long_packets = true;
            bt.begin_tuning();
            assert_eq!(bt.tune_todo, TUNE_DATA_LENGTH);
            // Once a connection.
            bt.tune_todo = 0;
            bt.begin_tuning();
            assert_eq!(bt.tune_todo, 0);

            let mut bt = BtController::new(BtTransport::new_for_test());
            bt.can_long_packets = true;
            bt.can_2m = true;
            // The phone already agreed long packets: not asked again.
            bt.link.speed.facts_mut().tx_octets = 251;
            bt.begin_tuning();
            assert_eq!(bt.tune_todo, TUNE_READ_PHY | TUNE_PHY);

            // With no phone listening there is never link work to do.
            assert!(!bt.link_work_due());
        });
    }

    #[test]
    fn transient_adv_error_classification() {
        assert!(is_transient_adv_error(BtError::TxTimeout));
        assert!(is_transient_adv_error(BtError::Timeout));
        assert!(is_transient_adv_error(BtError::HciStatus {
            opcode: HCI_LE_SET_ADVERTISING_ENABLE,
            status: HCI_STATUS_COMMAND_DISALLOWED,
        }));
        assert!(!is_transient_adv_error(BtError::InvalidPacket));
        assert!(!is_transient_adv_error(BtError::MalformedEvent));
        assert!(!is_transient_adv_error(BtError::HciStatus {
            opcode: HCI_LE_SET_ADVERTISING_ENABLE,
            status: 0x12,
        }));
    }
}
