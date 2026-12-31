//! What the phone says about its notifications, as `io_local_bt::ancs` hears it, taken into the
//! history, and the banner that goes with it. None of it is put in the log.

use super::*;
use io_local_bt::ancs::{CATEGORY_INCOMING_CALL, Kept, PhoneAlert, PhoneNotification};
use io_local_protocol::alerts::{AlertKind, banner_id};
use io_local_protocol::notify::{NotificationDismiss, NotificationToast, NotifyAppKind, NotifyMessage};

/// What the notification client is to follow: the ones in the history.
pub const FOLLOWED: Kept = Kept { has: |uid| board().has_notice(uid), wants_old: || board().has_lost_notices() };

/// Take in what the phone said. What it returns is for the shell, which knows the wearer's
/// rules for alerts.
pub fn phone_alert(said: &PhoneAlert) -> Option<NotifyMessage> {
    match said {
        PhoneAlert::Removed(uid) => {
            from_phone(FromPhone::Gone(*uid));
            Some(NotifyMessage::Dismiss(NotificationDismiss { id: banner_id(*uid, AlertKind::Other) }))
        }
        PhoneAlert::Acted { uid, taken } => {
            from_phone(FromPhone::Acted { uid: *uid, taken: *taken });
            None
        }
        // The firmware sends the reply on with it (`reply_from`).
        PhoneAlert::From(_) => None,
        PhoneAlert::New(one) | PhoneAlert::Changed(one) | PhoneAlert::Old(one) => {
            // Only the apps the wearer switched on in Lens. A copy: the board the name lives in
            // is about to be written to.
            let mut name = String::<24>::new();
            push_clipped(&mut name, board().notify_name(&one.app)?);
            let seen = Seen { uid: Some(one.uid), app: &name, from: &one.title, body: &one.message, positive: &one.positive, negative: &one.negative };
            // What Lens says on the phone about a reply given here is no news to its giver.
            if one.app.ends_with(".glasses") && one.title.starts_with("Reply ") {
                return None;
            }
            let banner = from_phone(match said {
                PhoneAlert::New(_) => FromPhone::New(seen),
                PhoneAlert::Changed(_) => FromPhone::Changed(seen),
                _ => FromPhone::Old(seen),
            });
            if let Some(kept) = board_mut().notice_of(one.uid) {
                kept.answered = one.category != CATEGORY_INCOMING_CALL && crate::reply::answers_app(&one.app);
            }
            banner.then(|| NotifyMessage::Toast(toast(one, &name)))
        }
    }
}

fn toast(one: &PhoneNotification, name: &str) -> NotificationToast {
    let is = |id: &str| one.app.eq_ignore_ascii_case(id);
    let calls = one.category == CATEGORY_INCOMING_CALL;
    let kind = if calls {
        AlertKind::Call
    } else if is("com.apple.mobiletimer") {
        AlertKind::Alarm
    } else {
        AlertKind::Other
    };
    let app = if is("com.apple.MobileSMS") {
        NotifyAppKind::Sms
    } else if calls || is("com.apple.mobilephone") {
        NotifyAppKind::PhoneCall
    } else if is("com.apple.mobilecal") {
        NotifyAppKind::Calendar
    } else {
        NotifyAppKind::Generic
    };
    let mut sender = String::new();
    for part in [name, if name.is_empty() { "" } else { ": " }, &one.title] {
        push_clipped(&mut sender, part);
    }
    let mut preview = String::new();
    push_clipped(&mut preview, &one.message);
    // How long it shows is the shell's to say.
    NotificationToast { id: banner_id(one.uid, kind), app, ttl_ms: 7000, sender, preview, icon_16x16: None }
}
