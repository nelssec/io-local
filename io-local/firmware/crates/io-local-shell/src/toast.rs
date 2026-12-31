//! Top-layer Notification Toast Overlay (`0x15` channel).
//!
//! io-local intentionally has **no Notification Center**: incoming notifications
//! come down from the top edge with [`SpringPreset::Snappy`] on [`depth::ELEVATED`] and go
//! back up after `ttl_ms` (default `4.5 s`). A banner is a black band right across the lens
//! that nothing shows through, with the page under it dimmed: an icon and a small label saying
//! where it is from, then the message at full brightness. A message too long for one line is
//! broken between words and the band grows downwards to hold it, up to [`TOAST_MAX_LINES`]
//! lines. A line under the message runs out as the banner's time does.

use heapless::String;
use io_local_anim::{Spring1D, SpringPreset, clamp01, lerp};
use io_local_protocol::notify::NotificationToast;
use io_local_protocol::notify::NotifyAppKind;

use crate::power::notify_kind_icon;
use io_local_ui::stroke::{self, Glyph, tier};
use io_local_ui::{
    RectF, RenderBackend, StateHasher, StereoPainter, TextAlign, VIEWPORT_H, VIEWPORT_W, VisualProps,
    depth, luma,
};

/// Resting off-screen top Y coordinate (`-58.0 px`).
pub const TOAST_HIDDEN_Y: f32 = -58.0;

/// Visible settled top Y coordinate (`6.0 px`).
pub const TOAST_VISIBLE_Y: f32 = 6.0;

/// A banner that is being read stays up for this many times its own time at most, and never
/// longer than [`HOLD_LONGEST_S`]: a head at rest on a sofa does not keep the display on.
pub const HOLD_TIMES: f32 = 3.0;
pub const HOLD_LONGEST_S: f32 = 30.0;
/// A banner shorter than this only says that something was done ("Marked 14:02"): it is read in
/// less, is not held, and leaves the crown to the page.
pub const HOLD_FROM_S: f32 = 3.0;

/// How much longer than `time_s` something shown for that long may stay while it is being read.
pub fn hold_s(time_s: f32) -> f32 {
    ((time_s * HOLD_TIMES).min(HOLD_LONGEST_S) - time_s).max(0.0)
}

/// Default toast display lifetime when `ttl_ms == 0` (`4.5 s`).
pub const DEFAULT_TOAST_TTL_S: f32 = 4.5;

/// The banner's content keeps to the same column as the dashboard's: this wide, centred.
pub const TOAST_W: f32 = 428.0;
/// The height of a banner with one line of message.
pub const TOAST_H: f32 = TOAST_FIRST_LINE_Y + TOAST_LINE_STEP + 2.0;

/// The size of the message, and of the small label over it.
const TOAST_TEXT_SIZE: u8 = 19;
const TOAST_LABEL_SIZE: u8 = 16;
/// Where things are in the band, from the left of the content column and the top of the lens.
const TOAST_LEFT: f32 = (VIEWPORT_W - TOAST_W) * 0.5;
const TOAST_ICON_X: f32 = TOAST_LEFT + 11.0;
const TOAST_ICON_Y: f32 = 26.0;
const TOAST_TEXT_X: f32 = TOAST_LEFT + 32.0;
const TOAST_LABEL_Y: f32 = 29.0;
/// The middle of the first line of the message.
const TOAST_FIRST_LINE_Y: f32 = 53.0;
/// The band never ends higher than this, however short the message: it covers the top of
/// the page whole, down to where the dashboard's clock ends, and does not cut it in two.
const TOAST_BAND_MIN_H: f32 = 116.0;
/// How much of the page's brightness is left under a banner.
const TOAST_PAGE_DIM: f32 = 0.36;

/// The most lines of message a banner shows. One longer than that ends in "...".
pub const TOAST_MAX_LINES: usize = 5;
/// From one line of the message to the next.
pub const TOAST_LINE_STEP: f32 = 26.0;
/// The width the message has, to the right of the icon.
pub const TOAST_TEXT_W: f32 = TOAST_W - 32.0;
/// The most bytes in one line of the message.
const TOAST_LINE_BYTES: usize = 128;

/// One line of a banner's message.
pub type ToastLine = String<TOAST_LINE_BYTES>;

/// The height of a banner whose message takes `lines` lines.
pub fn toast_height(lines: usize) -> f32 {
    TOAST_H + TOAST_LINE_STEP * lines.clamp(1, TOAST_MAX_LINES).saturating_sub(1) as f32
}

/// What is over the box for "Hey Claude" while it listens and while the answer is made.
pub const ASK_TITLE: &str = "Ask";

/// A banner of the glasses' own for a card, a task or a reminder: `title` over all of its
/// `words`, shown for `ttl_ms`. A newer one takes the place of the one showing.
pub fn own_card_toast(title: &str, words: &str, ttl_ms: u16) -> NotificationToast {
    let mut sender = String::new();
    for ch in title.chars() {
        if sender.push(ch).is_err() {
            break;
        }
    }
    let mut preview = String::new();
    for ch in words.chars().filter(|&ch| ch == '\n' || !ch.is_control()) {
        if preview.push(ch).is_err() {
            break;
        }
    }
    NotificationToast {
        id: io_local_app_sdk::OWN_TOAST_ID,
        app: io_local_protocol::notify::NotifyAppKind::Generic,
        ttl_ms,
        sender,
        preview,
        icon_16x16: None,
    }
}

/// `text` broken between words into lines no wider than `max_w`, as `measure` measures them.
/// A word wider than a line is cut to fit; a "\n" between two spaces begins a line. If there is more than [`TOAST_MAX_LINES`] lines of
/// it, the last line shown ends in "...".
pub fn wrap_toast_text(text: &str, max_w: f32, measure: &dyn Fn(&str) -> f32) -> heapless::Vec<ToastLine, TOAST_MAX_LINES> {
    wrap_toast_window(text, max_w, 0, measure).0
}

/// [`wrap_toast_text`] from line `first` on, and how many lines there are in all. The lines are
/// the same ones wherever it begins, so the words after "..." are in the next line down.
pub fn wrap_toast_window(text: &str, max_w: f32, first: usize, measure: &dyn Fn(&str) -> f32) -> (heapless::Vec<ToastLine, TOAST_MAX_LINES>, usize) {
    let mut out: heapless::Vec<ToastLine, TOAST_MAX_LINES> = heapless::Vec::new();
    let mut total = 0;
    let mut current = ToastLine::new();
    let mut ended = |line: ToastLine| {
        if total >= first {
            // Full: it is past the last line shown.
            let _ = out.push(line);
        }
        total += 1;
    };
    for word in text.split(' ').filter(|word| !word.is_empty()) {
        if word == "\n" {
            if !current.is_empty() {
                ended(core::mem::take(&mut current));
            }
            continue;
        }
        let mut longer = current.clone();
        let fits = (longer.is_empty() || longer.push(' ').is_ok())
            && longer.push_str(word).is_ok()
            && measure(&longer) <= max_w;
        if fits {
            current = longer;
            continue;
        }
        if !current.is_empty() {
            ended(core::mem::take(&mut current));
        }
        // A new line starts with this word, cut if it is wider than a whole line.
        for ch in word.chars() {
            if current.push(ch).is_err() {
                break;
            }
            if measure(&current) > max_w {
                current.pop();
                break;
            }
        }
    }
    if !current.is_empty() {
        ended(current);
    }
    if total > first + TOAST_MAX_LINES
        && let Some(last) = out.last_mut()
    {
        while !last.is_empty() && (last.len() + 3 > TOAST_LINE_BYTES || measure(last) + measure("...") > max_w) {
            last.pop();
        }
        while last.ends_with(' ') {
            last.pop();
        }
        let _ = last.push_str("...");
    }
    (out, total)
}

/// Logical pixel pitch for each 1-bit pixel of a 16×16 monochrome app icon (`16 × 1.5 = 24 px`).
pub const TOAST_ICON_PIXEL_PITCH: f32 = 1.5;

/// Side length (in source pixels) of an incoming 1-bit monochrome app icon bitmap.
const TOAST_ICON_GRID: usize = 16;

/// Where a banner is from, to say so in a word and an icon: its icon, its label, and its
/// message without any name the label already gives.
pub fn toast_source(toast: &NotificationToast) -> (Glyph, &str, &str) {
    let (sender, words) = (toast.sender.as_str(), toast.preview.as_str());
    if toast.id == io_local_app_sdk::OWN_TOAST_ID {
        // The glasses' own: a card, which is Claude's when it says so, a reminder, a to-do, a timer.
        if let Some(answer) = words.strip_prefix("Claude: ") {
            return (Glyph::Spark, "Claude", answer);
        }
        let icon = match sender {
            "Reminder" => Glyph::Bell,
            "To-do" => Glyph::Todo,
            timer if timer.starts_with("Timer") => Glyph::Timer,
            _ => Glyph::Spark,
        };
        return (icon, sender, words);
    }
    (Glyph::Bell, sender, words)
}

/// Top-layer notification banner overlay with spring drop-in and automatic TTL dismissal.
#[derive(Debug, Clone)]
pub struct ToastOverlay {
    active: Option<NotificationToast>,
    /// True while the toast is being presented (false once sliding out or empty).
    presenting: bool,
    /// Vertical spring driving `TOAST_HIDDEN_Y (-58.0) <-> TOAST_VISIBLE_Y (6.0)`.
    y_spring: Spring1D,
    /// Remaining display time in seconds while `presenting == true`.
    remaining_s: f32,
    /// Initial TTL in seconds (used to draw subtle remaining-time hairline).
    total_ttl_s: f32,
    /// ID of the most recently nod-acknowledged toast (useful for telemetry/tests).
    last_acknowledged_id: Option<u32>,
    /// The wearer seems to be reading it, as the shell last said.
    reading: bool,
    /// Seconds it has been up past its own time because of that.
    held_s: f32,
    /// The first line of the message shown, and how many there are, as last drawn.
    first_line: u8,
    lines: u8,
}

impl Default for ToastOverlay {
    fn default() -> Self {
        Self::new()
    }
}

impl ToastOverlay {
    /// Construct an empty, hidden [`ToastOverlay`].
    pub const fn new() -> Self {
        Self {
            active: None,
            presenting: false,
            y_spring: Spring1D::new(TOAST_HIDDEN_Y, SpringPreset::Snappy),
            remaining_s: 0.0,
            total_ttl_s: DEFAULT_TOAST_TTL_S,
            last_acknowledged_id: None,
            reading: false,
            held_s: 0.0,
            first_line: 0,
            lines: 0,
        }
    }

    /// Pop down a new [`NotificationToast`] from the top edge (`-58 px -> 6 px`).
    pub fn show(&mut self, toast: NotificationToast) {
        let ttl_s = if toast.ttl_ms == 0 {
            DEFAULT_TOAST_TTL_S
        } else {
            (toast.ttl_ms as f32) * 0.001
        };
        let was_hidden = !self.is_visible();
        // More of the message that is being read does not take the reader back to its beginning.
        let more = self.presenting
            && self.active.as_ref().is_some_and(|now| now.id == toast.id && now.sender == toast.sender && toast.preview.starts_with(now.preview.as_str()));
        if !more {
            (self.first_line, self.lines) = (0, 0);
        }
        (self.reading, self.held_s) = (false, 0.0);
        self.active = Some(toast);
        self.presenting = true;
        self.total_ttl_s = ttl_s;
        self.remaining_s = ttl_s;
        if was_hidden {
            self.y_spring.snap(TOAST_HIDDEN_Y);
        }
        self.y_spring.set_target(TOAST_VISIBLE_Y);
    }

    /// The crown was turned while it shows: its time begins again, and a message with more lines
    /// than fit moves on by as many.
    pub fn turned(&mut self, steps: i16) {
        if !self.presenting {
            return;
        }
        (self.remaining_s, self.held_s) = (self.total_ttl_s, 0.0);
        let last = self.lines.saturating_sub(TOAST_MAX_LINES as u8);
        self.first_line = (self.first_line as i16).saturating_add(steps).clamp(0, last as i16) as u8;
    }

    /// It shows, and there is no more of the message below the lines last drawn.
    pub fn is_at_end(&self) -> bool {
        self.presenting && self.first_line as usize + TOAST_MAX_LINES >= self.lines as usize
    }

    /// It shows, and there is something to read in it: see [`HOLD_FROM_S`].
    pub fn is_to_read(&self) -> bool {
        self.presenting && self.total_ttl_s >= HOLD_FROM_S
    }

    /// The box for "Hey Claude". It says what is going on, and goes at its time: with nothing asked
    /// there is nothing on it to read.
    fn is_ask(&self) -> bool {
        self.active.as_ref().is_some_and(|toast| toast.id == io_local_app_sdk::OWN_TOAST_ID && toast.sender == ASK_TITLE)
    }

    /// Whether the wearer seems to be reading it: then it stays past its own time, within
    /// [`hold_s`]. Said before each [`Self::tick`].
    pub fn set_reading(&mut self, reading: bool) {
        self.reading = reading;
    }

    /// It is up past its own time. Nothing on it moves then; the shell only looks whether it is
    /// still being read.
    pub const fn is_held(&self) -> bool {
        self.presenting && self.held_s > 0.0
    }

    /// The first line of the message shown, and how many it has.
    pub const fn lines(&self) -> (u8, u8) {
        (self.first_line, self.lines)
    }

    /// Dismiss the currently displayed toast if its `id` matches.
    pub fn dismiss_by_id(&mut self, id: u32) -> bool {
        if let Some(ref cur) = self.active
            && io_local_protocol::alerts::same_banner(cur.id, id)
        {
            self.start_hide();
            return true;
        }
        false
    }

    /// Acknowledge and smoothly dismiss the visible toast (triggered by `NodConfirm`).
    ///
    /// Returns the acknowledged toast ID if a banner was actively presenting.
    pub fn acknowledge(&mut self) -> Option<u32> {
        if !self.presenting {
            return None;
        }
        let id = self.active.as_ref().map(|t| t.id);
        self.last_acknowledged_id = id;
        self.start_hide();
        id
    }

    /// Begin smoothly sliding the active toast out (`6.0 -> -58.0`).
    pub fn start_hide(&mut self) {
        self.presenting = false;
        self.remaining_s = 0.0;
        if self.y_spring.value() <= TOAST_HIDDEN_Y + 0.5 {
            self.y_spring.snap(TOAST_HIDDEN_Y);
            self.active = None;
        } else {
            self.y_spring.set_target(TOAST_HIDDEN_Y);
        }
    }

    /// Immediately clear and hide any toast with zero animation (`ShakeSleep` / hard power cut).
    pub fn clear_immediate(&mut self) {
        self.active = None;
        self.presenting = false;
        self.remaining_s = 0.0;
        self.y_spring.snap(TOAST_HIDDEN_Y);
    }

    /// Be where it is going at once, with no slide: for when motion is reduced (the wearer's
    /// choice, walking, a low battery). The banner still shows for its time.
    pub fn settle_now(&mut self) {
        if self.active.is_none() {
            return;
        }
        self.y_spring.snap(self.y_spring.target());
        if !self.presenting {
            self.active = None;
        }
    }

    /// Advance the toast TTL timer and vertical spring by `dt_s` seconds.
    pub fn tick(&mut self, dt_s: f32) {
        if !dt_s.is_finite() || dt_s <= 0.0 {
            return;
        }
        if self.presenting {
            self.remaining_s = (self.remaining_s - dt_s).max(0.0);
            if self.remaining_s <= 0.0 {
                self.held_s += dt_s;
                let longest = if self.is_to_read() && !self.is_ask() { hold_s(self.total_ttl_s) } else { 0.0 };
                if !self.reading || self.held_s > longest {
                    self.start_hide();
                }
            }
        }
        self.y_spring.step(dt_s);
        if !self.presenting && self.y_spring.value() <= TOAST_HIDDEN_Y + 0.5 {
            self.y_spring.snap(TOAST_HIDDEN_Y);
            self.active = None;
        } else if self.y_spring.is_settled(Spring1D::DEFAULT_EPS) {
            self.y_spring.snap(self.y_spring.target());
            if !self.presenting {
                self.active = None;
            }
        }
    }

    /// Returns `true` if a toast is actively presenting and eligible for `NodConfirm` dismissal.
    #[inline]
    pub const fn is_presenting(&self) -> bool {
        self.presenting && self.active.is_some()
    }

    /// Returns `true` while the toast is visible on screen (presenting OR sliding out).
    ///
    /// Includes frame 0 right after [`Self::show`] (when `presenting == true` even while
    /// `y_spring` is still at [`TOAST_HIDDEN_Y`]) so inbound notifications reliably wake the
    /// display from `PowerState::Off`.
    #[inline]
    pub fn is_visible(&self) -> bool {
        self.active.is_some()
            && (self.presenting || self.y_spring.value() > TOAST_HIDDEN_Y + 0.5)
    }

    /// Remaining presentation lifetime in seconds while presenting (`0.0` once hiding or idle).
    #[inline]
    pub const fn remaining_s(&self) -> f32 {
        self.remaining_s
    }

    /// Current logical pixel width of the bottom remaining-TTL countdown hairline.
    #[inline]
    pub fn progress_bar_width(&self) -> f32 {
        if !self.presenting || self.total_ttl_s <= 0.0 || self.remaining_s <= 0.0 {
            return 0.0;
        }
        let frac = clamp01(self.remaining_s / self.total_ttl_s);
        lerp(0.0, TOAST_TEXT_W, frac)
    }

    /// Returns `true` while the toast is visibly moving (slide-in / slide-out spring) OR
    /// actively counting down its bottom TTL progress hairline.
    ///
    /// Returns `false` the instant the toast is hidden (`!self.is_visible()`), allowing the
    /// shell to immediately return to zero-power clock-gated idle.
    #[inline]
    pub fn is_animating(&self) -> bool {
        if !self.is_visible() {
            return false;
        }
        !self.y_spring.is_settled(Spring1D::DEFAULT_EPS)
            || (self.presenting && self.total_ttl_s > 0.0 && self.remaining_s > 0.0)
    }

    /// Current vertical top coordinate `y` (`-58.0..=6.0`).
    #[inline]
    pub const fn current_y(&self) -> f32 {
        self.y_spring.value()
    }

    /// Normalized visibility in `[0.0, 1.0]` (`0.0` at `-58 px`, `1.0` at `6 px`).
    #[inline]
    pub fn visibility_01(&self) -> f32 {
        clamp01((self.y_spring.value() - TOAST_HIDDEN_Y) / (TOAST_VISIBLE_Y - TOAST_HIDDEN_Y))
    }

    /// Borrow the active toast payload, if any.
    #[inline]
    pub const fn active_toast(&self) -> Option<&NotificationToast> {
        self.active.as_ref()
    }

    /// ID of the most recently acknowledged toast, if any.
    #[inline]
    pub const fn last_acknowledged_id(&self) -> Option<u32> {
        self.last_acknowledged_id
    }

    /// Contribute toast state into [`StateHasher`] for power-saving dirty tracking.
    pub fn state_hash(&self, h: &mut StateHasher) {
        h.write_bool(self.is_visible());
        h.write_bool(self.presenting);
        if let Some(ref t) = self.active {
            h.write_u32(t.id);
            h.write_u8(t.app.to_u8());
            h.write_str(t.sender.as_str());
            h.write_str(t.preview.as_str());
            if let Some(ref bits) = t.icon_16x16 {
                h.write_bool(true);
                h.write_bytes(bits);
            } else {
                h.write_bool(false);
            }
        } else {
            h.write_u32(0);
        }
        h.write_u8(self.first_line);
        h.write_f32_quantized(self.y_spring.value(), 0.25);
        if self.presenting && self.total_ttl_s > 0.0 {
            // Quarter-pixel quantization (`bar_w_q4`) so every 60 Hz shrink step of the
            // bottom countdown progress hairline triggers a crisp redraw.
            h.write_f32_quantized(self.progress_bar_width(), 0.25);
        }
    }

    /// Draw the banner over whatever is on the lens.
    /// How far down from the top the banner covers the page now, with black nothing shows through.
    pub fn covers<B: RenderBackend>(&self, painter: &StereoPainter<'_, B>) -> f32 {
        let vis = self.visibility_01();
        match self.active {
            Some(ref toast) if vis > 0.005 => {
                let measure = |text: &str| painter.measure_text(text, TOAST_TEXT_SIZE).0;
                let lines = wrap_toast_window(toast_source(toast).2, TOAST_TEXT_W, self.first_line as usize, &measure).0.len();
                toast_height(lines).max(TOAST_BAND_MIN_H) * vis
            }
            _ => 0.0,
        }
    }

    /// `page_lit`: what is under the banner stays as bright as it is (the teleprompter: it is
    /// being read aloud).
    pub fn render<B: RenderBackend>(&mut self, painter: &mut StereoPainter<'_, B>, page_lit: bool) {
        let Some(ref toast) = self.active else {
            return;
        };
        let vis = self.visibility_01();
        if vis <= 0.005 {
            return;
        }

        let (icon, label, words) = toast_source(toast);
        // The message, broken into the lines it needs; the band is as tall as they are.
        let (lines, total) = {
            let measure = |text: &str| painter.measure_text(text, TOAST_TEXT_SIZE).0;
            wrap_toast_window(words, TOAST_TEXT_W, self.first_line as usize, &measure)
        };
        self.lines = total.min(u8::MAX as usize) as u8;
        let height = toast_height(lines.len());
        // It comes down from above the lens, and the page dims as it comes.
        let band = height.max(TOAST_BAND_MIN_H);
        let bottom = band * vis;

        // The page under the banner, dimmed: black laid over it, so it is still there to come
        // back to but does not compete.
        if !page_lit {
            let dim = luma::scale_alpha(255, (1.0 - TOAST_PAGE_DIM) * vis);
            painter.fill_rect(RectF::from_min_max(-40.0, bottom, VIEWPORT_W + 40.0, VIEWPORT_H + 40.0), 0.0, luma::BG, dim);
        }
        // The band itself: black that nothing shows through, right across the lens.
        painter.fill_rect(RectF::from_min_max(-40.0, -40.0, VIEWPORT_W + 40.0, bottom), 0.0, luma::BG, 255);

        let layer = VisualProps::IDENTITY.with_depth(depth::ELEVATED).with_offset(0.0, bottom - band);
        painter.with_layer(layer, |p| {
            // Where it is from: the app's own picture if the phone sent one, else an icon.
            if let Some(ref bits) = toast.icon_16x16
                && bits.iter().any(|&b| b != 0)
            {
                draw_bitmap_icon_16x16(p, bits, TOAST_ICON_X, TOAST_ICON_Y, TOAST_ICON_PIXEL_PITCH, tier::PEAK, 255);
            } else if toast.id != io_local_app_sdk::OWN_TOAST_ID && toast.app != NotifyAppKind::Generic {
                // An app the glasses know by sight keeps its own mark.
                p.draw_icon(notify_kind_icon(toast.app), TOAST_ICON_X, TOAST_ICON_Y, 20.0, 0.0, tier::PEAK, 255);
            } else {
                stroke::draw_glyph(p, icon, TOAST_ICON_X, TOAST_ICON_Y, 22.0, tier::PEAK);
            }
            let label = truncate_to_width(p, label, TOAST_LABEL_SIZE, TOAST_TEXT_W);
            p.draw_text(label.as_str(), TOAST_TEXT_X, TOAST_LABEL_Y, TOAST_LABEL_SIZE, tier::TEXT, 255, TextAlign::Left);

            // The message: the brightest thing on the lens.
            for (row, line) in lines.iter().enumerate() {
                let y = TOAST_FIRST_LINE_Y + TOAST_LINE_STEP * row as f32;
                p.draw_text(line.as_str(), TOAST_TEXT_X, y, TOAST_TEXT_SIZE, tier::PEAK, 255, TextAlign::Left);
            }

            // How much of its time is left, as a line that runs out.
            let y = height - 6.0;
            p.stroke_line(TOAST_TEXT_X, y, TOAST_TEXT_X + TOAST_TEXT_W, y, 2.0, true, tier::TRACE, 255);
            let left = self.progress_bar_width();
            if left > 1.0 {
                p.stroke_line(TOAST_TEXT_X, y, TOAST_TEXT_X + left, y, 2.0, true, tier::TEXT, 255);
            }
        });
    }
}

/// Render a 16×16 1-bit row-major MSB-first monochrome app icon bitmap centered at `(cx, cy)`
/// using merged horizontal `fill_rect` runs (zero texture/atlas overhead).
fn draw_bitmap_icon_16x16<B: RenderBackend>(
    painter: &mut StereoPainter<'_, B>,
    bits: &[u8; 32],
    cx: f32,
    cy: f32,
    pitch: f32,
    luma_val: u8,
    alpha: u8,
) {
    let side = (TOAST_ICON_GRID as f32) * pitch;
    let origin_x = cx - side * 0.5;
    let origin_y = cy - side * 0.5;

    for y in 0..TOAST_ICON_GRID {
        let row_bits = u16::from_be_bytes([bits[y * 2], bits[y * 2 + 1]]);
        if row_bits == 0 {
            continue;
        }
        let ry = origin_y + (y as f32) * pitch;
        let mut x = 0usize;
        while x < TOAST_ICON_GRID {
            while x < TOAST_ICON_GRID && (row_bits & (0x8000u16 >> x)) == 0 {
                x += 1;
            }
            if x >= TOAST_ICON_GRID {
                break;
            }
            let x0 = x;
            while x < TOAST_ICON_GRID && (row_bits & (0x8000u16 >> x)) != 0 {
                x += 1;
            }
            let run_rect = RectF::new(
                origin_x + (x0 as f32) * pitch,
                ry,
                ((x - x0) as f32) * pitch,
                pitch,
            );
            painter.fill_rect(run_rect, 0.0, luma_val, alpha);
        }
    }
}

/// Zero-allocation UTF-8 char-boundary truncation fitting within `max_w` logical pixels.
fn truncate_to_width<B: RenderBackend>(
    painter: &StereoPainter<'_, B>,
    text: &str,
    size_px: u8,
    max_w: f32,
) -> String<128> {
    let mut out: String<128> = String::new();
    let (full_w, _) = painter.measure_text(text, size_px);
    if full_w <= max_w {
        for ch in text.chars() {
            if out.push(ch).is_err() {
                break;
            }
        }
        return out;
    }

    let (ell_w, _) = painter.measure_text("...", size_px);
    let budget = (max_w - ell_w).max(0.0);
    for ch in text.chars() {
        let mut candidate = out.clone();
        if candidate.push(ch).is_err() {
            break;
        }
        let (cw, _) = painter.measure_text(candidate.as_str(), size_px);
        if cw > budget {
            break;
        }
        out = candidate;
    }
    let _ = out.push_str("...");
    out
}
