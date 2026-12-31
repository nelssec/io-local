//! The raw samples of the motion sensor on their way to a hosted app that asked for them
//! (`HostedMessage::Motion`). They come out of readings the glasses make anyway while the display is
//! on; without such an app nothing here runs.
//!
//! `version, tag, MSG_SAMPLES, session, number of the message, rate, milliseconds at the last sample
//! (4), how many samples (always five now), 0`, and for each six `i16`: acceleration in thousandths of g and turning in
//! tenths of a degree a second, about the axes to the right, ahead and up. The number goes on for a
//! message that was not sent, so that the phone sees the gap.

use crate::{APP_TAG_HOSTED, PROTOCOL_VERSION};

pub const MSG_SAMPLES: u8 = 0x15;
/// Samples a second that can be asked for.
pub const RATES: [u8; 3] = [10, 25, 50];
const HEAD: usize = 12;
const EACH: usize = 5;
pub const SAMPLES_BYTES: usize = HEAD + EACH * 12;

/// Makes the messages: two to ten a second. The sensor is read more often than any app may have
/// it, so each sample is the mean since the last one.
pub struct MotionStream {
    /// The session and rate it runs for.
    of: [u8; 2],
    number: u8,
    count: u8,
    due_ms: u32,
    read: f32,
    sum: [f32; 6],
    /// The samples of the next message.
    next: [i16; EACH * 6],
    /// The newest whole message, which stays as it is while the next is gathered.
    message: [i16; SAMPLES_BYTES / 2],
}

impl MotionStream {
    pub const fn new() -> Self {
        Self { of: [0; 2], number: 0, count: 0, due_ms: 0, read: 0.0, sum: [0.0; 6], next: [0; EACH * 6], message: [0; SAMPLES_BYTES / 2] }
    }

    #[inline(never)]
    fn next_sample(&mut self) {
        (self.read, self.sum) = (0.0, [0.0; 6]);
    }

    /// One reading (g about three axes, degrees a second about them), for this session and rate; with a rate of 0 there is nothing to do. `true`:
    /// there is a new message.
    #[inline(never)]
    pub fn push(&mut self, of: [u8; 2], reading: &[f32; 6], now_ms: u32) -> bool {
        if self.of != of {
            (self.of, self.number, self.count, self.due_ms) = (of, 0, 0, now_ms);
            self.next_sample();
        }
        let step = match of[1] {
            0 => return false,
            rate => 1000 / rate as u32,
        };
        for (sum, value) in self.sum.iter_mut().zip(reading) {
            *sum += value;
        }
        self.read += 1.0;
        let since = now_ms.wrapping_sub(self.due_ms);
        if since < step {
            return false;
        }
        // The time the last one was due. After a gap it goes on from now, and does not catch up.
        self.due_ms = if since < 2 * step { self.due_ms.wrapping_add(step) } else { now_ms };
        let first = self.count as usize * 6;
        for n in 0..6 {
            let unit = if n < 3 { 1000.0 } else { 10.0 };
            if let Some(to) = self.next.get_mut(first + n) {
                *to = (self.sum[n] * unit / self.read) as i32 as i16;
            }
        }
        self.next_sample();
        self.count += 1;
        if self.count < EACH as u8 {
            return false;
        }
        let word = |low, high| i16::from_le_bytes([low, high]);
        let (head, samples) = self.message.split_at_mut(HEAD / 2);
        head.copy_from_slice(&[
            word(PROTOCOL_VERSION, APP_TAG_HOSTED),
            word(MSG_SAMPLES, of[0]),
            word(self.number, of[1]),
            now_ms as i16,
            (now_ms >> 16) as i16,
            EACH as i16,
        ]);
        samples.copy_from_slice(&self.next);
        self.number = self.number.wrapping_add(1);
        self.count = 0;
        true
    }

    /// Copies the newest message to the front of `to`, and says how long it is: 0 if it is not of
    /// this session, or no more are wanted.
    pub fn message(&self, of: [u8; 2], to: &mut [u8]) -> usize {
        if of[1] == 0 || self.message[1].to_le_bytes()[1] != of[0] {
            return 0;
        }
        for (to, word) in to.chunks_exact_mut(2).zip(&self.message) {
            to.copy_from_slice(&word.to_le_bytes());
        }
        SAMPLES_BYTES
    }
}

impl Default for MotionStream {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(bytes: &[u8], at: usize) -> i16 {
        i16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    /// Reads for ten seconds as the glasses do, and gives the messages.
    fn run(stream: &mut MotionStream, rate: u8, every_ms: u32, from_ms: u32) -> std::vec::Vec<std::vec::Vec<u8>> {
        let mut bytes = [0; SAMPLES_BYTES];
        let mut made = std::vec::Vec::new();
        for n in 0..10_000 / every_ms {
            if stream.push([3, rate], &[0.0, -0.5, 1.0, -12.5, 0.0, 2000.0], from_ms.wrapping_add(n * every_ms)) {
                let len = stream.message([3, rate], &mut bytes);
                made.push(bytes[..len].to_vec());
            }
        }
        made
    }

    #[test]
    fn each_rate_is_held_in_two_to_ten_messages_a_second() {
        // Every 5 ms, and as slow as the round is with the compass and the light in it.
        for every_ms in [5, 7] {
            for rate in RATES {
                let made = run(&mut MotionStream::default(), rate, every_ms, 1000);
                let samples = made.iter().map(|m| m[10] as usize).sum::<usize>();
                assert!(samples.abs_diff(rate as usize * 10) <= 5, "{samples} at {rate}, read every {every_ms} ms");
                assert!(made.iter().all(|m| m[10] == 5 && m.len() == 72));
                for (at, m) in made.iter().enumerate() {
                    assert_eq!(m[..6], [1, 4, MSG_SAMPLES, 3, at as u8, rate]);
                    for sample in 0..5 {
                        let values: std::vec::Vec<i16> = (0..6).map(|n| word(m, HEAD + sample * 12 + n * 2)).collect();
                        assert_eq!(values, [0, -500, 1000, -125, 0, 20_000]);
                    }
                }
            }
        }
    }

    #[test]
    fn a_sample_is_the_mean_a_gap_is_not_made_up_for_and_the_clock_may_run_over() {
        let (mut stream, mut bytes, mut got) = (MotionStream::new(), [0; SAMPLES_BYTES], std::vec::Vec::new());
        for n in 0..41u32 {
            if stream.push([1, 50], &[if n % 2 == 0 { 1.0 } else { 3.0 }, 0.0, 0.0, 0.0, 0.0, 0.0], n * 5) {
                assert_eq!(stream.message([1, 50], &mut bytes), 72);
                got.push(word(&bytes, HEAD + 12));
            }
        }
        assert_eq!(got, [2000, 2000]);
        // A second with nothing read, then one reading: one sample and no more.
        assert!(!stream.push([1, 50], &[1.0; 6], 1200));
        assert_eq!(stream.count, 1);
        assert_eq!(run(&mut MotionStream::new(), 50, 5, u32::MAX - 5000).len(), 99);
        // Another session or rate begins afresh, and what was made for the last is not given out.
        stream.push([2, 50], &[1.0; 6], 1205);
        assert_eq!((stream.count, stream.number, stream.read), (0, 0, 1.0));
        assert_eq!([stream.message([2, 50], &mut bytes), stream.message([1, 0], &mut bytes)], [0; 2]);
        // Not asked for: nothing is gathered.
        assert!((0..500).all(|n| !stream.push([2, 0], &[1.0; 6], n * 5)));
        assert_eq!((stream.read, stream.sum), (0.0, [0.0; 6]));
    }
}
