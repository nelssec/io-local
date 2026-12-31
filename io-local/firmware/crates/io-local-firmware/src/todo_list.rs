//! The to-do list on the storage chip, and what was done to it here while the phone was away.
//!
//! When to write and what is `io_local_app_dashboard`'s (`kept_list.rs`, tested on the host). It lies in
//! the store of the dashboards and scripts (`dash::with_store`: blocks 996 to 999, nothing written in the
//! first 75 seconds or while an update is running), in a place of its own.

use io_local_app_dashboard::{Keeping, keep_list, late_add, list_keeping, list_waits, load_list};
use io_local_hal::log_println;
use io_local_storage::dash_log::TODO_LIST;

use crate::dash::{again_in_ms, with_store};
use crate::events::{BleOutbound, post_ble_outbound};

/// How long a store that cannot be written is left alone.
const REFUSED_MS: u32 = 600_000;

/// The sensors task's part: two looks at the board when there is nothing to do.
#[inline(never)]
pub fn step() {
    if let Some(add) = late_add() {
        post_ble_outbound(BleOutbound::TodoAdd(add));
    }
    let save = match list_keeping(io_local_hal::time::now_ms() as u32) {
        Keeping::Nothing => return,
        Keeping::Load => false,
        Keeping::Save => true,
    };
    let clock = crate::clock::since_2020();
    let done = with_store(save, |shelf| if save { keep_list(shelf, TODO_LIST, clock) } else { load_list(shelf, TODO_LIST, clock) });
    if let Err(why) = done {
        match again_in_ms(why) {
            // Asked again at the next round.
            Some(_) => {}
            None => {
                if save {
                    log_println!("[TODO] the list is not stored: {}", why);
                }
                list_waits(REFUSED_MS);
            }
        }
    }
}
