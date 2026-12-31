//! The phone: io-local's own radio start, link and watch over it, with the recovery's few answers.

use super::*;
use core::fmt::Write;
use embassy_futures::select::{Either3, select3};
use heapless::String;
use io_local_bt::radio_watch::{Do, Seen, Watch};
use io_local_bt::rnlink::Business;
use io_local_bt::{BleAppEvent, BtController, LinkWake, hci, link_service::DiagProvider};

struct Answers;

impl DiagProvider for Answers {
    fn os_version(&self) -> &str {
        "recovery 1"
    }
    fn battery_level_pct(&self) -> u8 {
        #[cfg(feature = "charger")]
        return charger::LEVEL.load(Relaxed);
        #[cfg(not(feature = "charger"))]
        0
    }
    fn can_end_trial(&self) -> bool {
        false
    }
    fn write_boot_status_json(&mut self, out: &mut String<384>) {
        let copy = matches!(recovery_chip::running_copy(), Copy::B) as u8;
        let (package, restoring) = (recovery_choice::package_ready(&NOW) as u8, recovery_choice::restoring(&NOW) as u8);
        let _ = write!(out, "{{\"os\":\"recovery\",\"copy\":{copy},\"package\":{package},\"restoring\":{restoring},\"bat\":{}", self.battery_level_pct());
        // The checksum of each copy, 0 for one that is not whole, and how far the writing of the other one is.
        #[cfg(feature = "replace")]
        {
            let (me, other) = (recovery_chip::running_copy(), recovery_chip::running_copy().other());
            let (done, of) = replace::progress();
            let _ = write!(out, ",\"crc\":{},\"other\":{},\"done\":{done},\"of\":{of}", replace::sum_of(me), replace::sum_of(other));
        }
        let _ = out.push('}');
    }
    fn read_ram_log_chunk(&mut self, from: u32, buf: &mut [u8]) -> (usize, bool) {
        let (count, _, more) = io_local_boot::read_ram_log_chunk(from as usize, buf);
        (count, more)
    }
    fn write_telemetry_json(&mut self, out: &mut String<384>) {
        self.write_boot_status_json(out);
    }
    #[cfg(feature = "update")]
    fn fast_ota_begin(&mut self, size: u32, crc32: u32, sha256: &[u8; 32], out: &mut String<160>) {
        update::state().begin(size, crc32, sha256, out);
    }
    #[cfg(feature = "update")]
    fn fast_ota_data(&mut self, offset: u32, data: &[u8], want_ack: bool, out: &mut String<128>) -> bool {
        update::state().data(offset, data, want_ack, out)
    }
    #[cfg(feature = "update")]
    fn fast_ota_commit(&mut self, out: &mut String<160>) -> Option<(u32, u32)> {
        update::state().commit(out)
    }
}

/// Who asked last, for the answers.
struct Link {
    bt: BtController,
    business: Business,
}

impl Link {
    async fn event(&mut self, event: BleAppEvent) {
        match event {
            BleAppEvent::Registered { .. } => recovery_reached(),
            #[cfg(feature = "update")]
            BleAppEvent::FastOtaCommitReady { size, crc32 } => {
                Timer::after(Duration::from_millis(150)).await;
                self.bt.hang_up().await;
                #[cfg(feature = "charger")]
                charger::poke();
                update::write(size, crc32);
            }
            BleAppEvent::AppMessage { business, payload } => {
                self.business = business;
                unsafe { recovery_message(payload.as_ptr(), payload.len()) };
            }
            _ => {}
        }
    }
}

#[embassy_executor::task]
pub async fn task() {
    while BUSY.load(Relaxed) {
        Timer::after(Duration::from_millis(200)).await;
    }
    let (mut answers, mut watch) = (Answers, Watch::new());
    let mut link = Link { bt: BtController::from_hardware(), business: Business::Other(0) };
    let _ = link.bt.init().await;
    loop {
        let bt = &mut link.bt;
        let seen = Seen {
            now_ms: io_local_hal::time::now_ms() as u32,
            connected: bt.connection_handle().is_some(),
            advertising: bt.advertising_confirmed(),
            silence: hci::silence(),
            // Not io-local's "cannot advertise": a radio that never came up has to be tried again.
            hands_off: false,
            resting: false,
            display_on: false,
        };
        match watch.step(&seen) {
            Do::Nothing | Do::Good => {}
            Do::Advertise => {
                bt.advertise_afresh().await;
            }
            Do::StartAfresh => {
                bt.restart_host().await;
            }
            // Counts as a failed start if no phone was ever connected: after 8 the other copy has its turn.
            Do::Restart => io_local_boot::soc_reset(false),
        }
        match select3(bt.wait_rx_or_link_work(), ANSWERS.receive(), Timer::after(Duration::from_secs(2))).await {
            Either3::First(LinkWake::Packet(packet)) => {
                if let Some(e) = link.bt.handle_rx_packet(packet, &mut answers).await {
                    link.event(e).await;
                }
                while let Some(e) = link.bt.pop_pending_event() {
                    link.event(e).await;
                }
            }
            Either3::First(LinkWake::Work) => link.bt.pump_link_work().await,
            Either3::Second(answer) => {
                let _ = link.bt.send_rnlink_frame(link.business, false, &(answer as u32).to_le_bytes()).await;
            }
            Either3::Third(()) => link.bt.probe().await,
        }
    }
}
