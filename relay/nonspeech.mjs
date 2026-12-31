// Sound that is not speech, kept out of the transcript and off the lens: clicks and taps before Whisper is asked,
// and what Whisper writes for a sound nobody said afterwards. Both ways are careful with real speech: a short
// "Thank you." stays unless the sound says that nobody spoke, and speech under the noise of a car gets a second look.
//
// Nothing here keeps sound or words. It is given a recording or a line and says what to make of it.

const RATE = 16000;
const FRAME = 80;                  // 5 ms
// Longer recordings are not looked at for clicks: there is speech in them somewhere, or the detector says not.
const LONGEST = 30;

/** Seconds of speech the second look has to find. More than the first has to: it listens harder. */
export const SECOND_MIN = 0.5;

// A two-pole high-pass filter, on a copy.
function highPass(samples, cut, q) {
  const w = (2 * Math.PI * cut) / RATE;
  const a = Math.sin(w) / (2 * q);
  const c = Math.cos(w);
  const [b0, b1, a1, a2] = [(1 + c) / 2 / (1 + a), -(1 + c) / (1 + a), (-2 * c) / (1 + a), (1 - a) / (1 + a)];
  const out = new Float32Array(samples.length);
  let [x1, x2, y1, y2] = [0, 0, 0, 0];
  for (let i = 0; i < samples.length; i += 1) {
    const x = samples[i];
    const y = b0 * x + b1 * x1 + b0 * x2 - a1 * y1 - a2 * y2;
    [x2, x1, y2, y1] = [x1, x, y1, y];
    out[i] = y;
  }
  return out;
}

/**
 * A copy for the speech detector's second look: without the rumble of a car or the wind (all below 250 Hz), and
 * brought up to a plain level. Samples from -1 to 1. Whisper is never given this: it hears worse with it.
 */
export function clearer(samples) {
  const cut = highPass(highPass(samples, 250, 0.54), 250, 1.31);
  let sum = 0;
  for (const one of cut) sum += one * one;
  const level = Math.sqrt(sum / (cut.length || 1));
  const gain = Math.min(20, 0.05 / Math.max(level, 1e-6));
  return cut.map((one) => Math.max(-1, Math.min(1, one * gain)));
}

// How much a stretch repeats itself at the pitch of a voice (70 to 400 Hz), 0 to 1.
function pitched(samples, from, size = 640) {
  if (from < 0 || from + size > samples.length) return 0;
  let best = 0;
  for (let lag = 40; lag <= 228; lag += 2) {
    let [cross, one, two] = [0, 0, 0];
    for (let i = from; i + lag < from + size; i += 1) {
      cross += samples[i] * samples[i + lag];
      one += samples[i] * samples[i];
      two += samples[i + lag] * samples[i + lag];
    }
    best = Math.max(best, cross / (Math.sqrt(one * two) || 1));
  }
  return best;
}

/**
 * Whether a 16 kHz mono 16-bit WAV holds nothing but clicks, taps or typing: every sound in it stands well out of
 * the quiet, is over within 60 ms, and has no pitch of a voice in it. A vowel lasts longer than that.
 */
export function onlyClicks(wav) {
  const start = wav.indexOf("data") + 8;
  const count = start < 8 ? 0 : Math.floor((wav.length - start) / 2);
  if (count < FRAME * 20 || count > LONGEST * RATE) return false;
  const raw = new Float32Array(count);
  for (let i = 0; i < count; i += 1) raw[i] = wav.readInt16LE(start + i * 2) / 32768;
  const samples = highPass(raw, 150, 0.7071);
  const levels = [];
  for (let at = 0; at + FRAME <= count; at += FRAME) {
    let sum = 0;
    for (let i = at; i < at + FRAME; i += 1) sum += samples[i] * samples[i];
    levels.push(Math.max(-75, 10 * Math.log10(sum / FRAME + 1e-12)));
  }
  const sorted = [...levels].sort((a, b) => a - b);
  const floor = sorted[Math.floor(sorted.length * 0.2)];
  const peak = sorted[sorted.length - 1];
  if (peak < floor + 18) return false;
  const runs = [];
  levels.forEach((level, i) => {
    if (level < Math.max(floor + 12, peak - 30)) return;
    const last = runs[runs.length - 1];
    if (last && i - last[1] <= 2) last[1] = i;
    else runs.push([i, i]);
  });
  const active = runs.reduce((sum, [from, to]) => sum + to - from + 1, 0);
  if (active > levels.length / 2 || runs.some(([from, to]) => to - from + 1 > 12)) return false;
  // Faster than anybody types it is a buzz or a rattle, and that is not known here.
  if (runs.length > 25 * (count / RATE)) return false;
  // One with a pitch may be the top of a word that the noise around it hides.
  return !runs.some(([from, to]) => pitched(samples, Math.round(((from + to + 1) / 2) * FRAME) - 320) > 0.7);
}

// --- what Whisper wrote --------------------------------------------------------------------------------------

const SOUND = "typing|keyboard|click\\w*|clack\\w*|tapp?(?:ing|s)?|knock\\w*|breath\\w*|inhal\\w*|exhal\\w*|sigh\\w*|cough\\w*|sneez\\w*|sniff\\w*|laugh\\w*|chuckl\\w*|giggl\\w*|gasp\\w*|groan\\w*|yawn\\w*|snor\\w*|throat|hum(?:s|ming)|whistl\\w*|nois\\w*|static|beep\\w*|buzz\\w*|silence|pause|blank_audio|inaudible|unintelligible|indistinct|footsteps?|door|rustl\\w*|applause|music\\w*|singing|jingle|engine|wind|geräusch\\w*|musik|lachen|husten|seufz\\w*|räuspern";
const MARKED = "\\[[^\\]]{0,60}\\]|\\([^)]{0,60}\\)|\\*[^*]{1,60}\\*";
const ONLY_MARKED = new RegExp(`^(?:\\s|[.,!?…♪♫🎵🎶]|${MARKED})*$`, "u");
const TAG = new RegExp(`(?:\\[|\\(|\\*)(?:[^\\])*]{0,40}\\b)?(?:${SOUND})(?:\\b[^\\])*]{0,40})?(?:\\]|\\)|\\*)`, "giu");
// Laughing, sighing and the like, spelt out. "Hmm", "uh-huh" and "mm-hmm" are answers and are left.
const SPELT = /^(?:(?:a?ha(?:[- ,]*ha)+h?|he(?:[- ,]*he)+h?|phew|achoo|a+h{2,}|u+gh+|sniff|sigh|cough)[\s.,!?…-]*)+$/i;

// Lines Whisper is known to write for noise. People say them too, so one goes only when the sound says so as well.
const INVENTED = /^(?:(?:thank you|thanks)(?: (?:very|so) much)?|(?:thank you ){2,}|you|bye(?: bye)*|okay|so|oh|yeah|i m sorry|the end|see you (?:next time|in the next (?:one|video))|(?:vielen )?dank(?:e(?: schön)?)?|tschüss|gracias|merci|amen)$/;

const plainly = (text) => text.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim();

// The same one to four words again and again, and little else: how many times over, or 0.
function timesOver(words) {
  let most = 0;
  for (let size = 1; size <= 4; size += 1) {
    for (let from = 0; from + size <= words.length; from += 1) {
      const one = words.slice(from, from + size).join(" ");
      let times = 1;
      while (words.slice(from + times * size, from + (times + 1) * size).join(" ") === one) times += 1;
      if (times * size >= words.length * 0.8) most = Math.max(most, times);
    }
  }
  return most;
}

/** No more unsure of its words than this, where the speech detector itself needed a second look. */
export const SURE = -0.8;

/**
 * What of a line Whisper wrote was said by somebody: { text, why, noted }. `text` is "" when none of it was, and `why` then
 * says so in a word for the log. `noted` is whether music, laughter or applause was among the sounds taken out, which the
 * rule for television goes by (`isNoted`, media.mjs).
 *
 * `sound` is what is known beside the words, each left out where it is not known:
 *   speech    seconds of it the speech detector took for speech
 *   doubt     the detector heard speech only at a second look, or there is nothing but clicks in it
 *   noSpeech  Whisper's own no_speech_prob, 0 to 1
 *   sure      Whisper's avg_logprob: 0 is certain, under -1 is a guess
 */
export function wordsOnly(written, sound = {}, isNoted = () => false) {
  const whole = String(written || "").replace(/\s+/g, " ").trim();
  if (!whole) return { text: "", why: "", noted: false };
  const none = (why) => ({ text: "", why, noted: isNoted(whole) });
  if (ONLY_MARKED.test(whole)) return none("a sound");
  // What Whisper put notes around is a song's words, and stays as it is for the rule about television.
  const text = /[♪♫🎵🎶]/u.test(whole) ? whole : whole.replace(TAG, " ").replace(/\s+([.,!?…])/g, "$1").replace(/^[\s.,!?…]+/, "").replace(/\s+/g, " ").trim();
  if (!text) return none("a sound");
  const noted = text !== whole && isNoted(whole);
  if (SPELT.test(text)) return none("a sound");

  const { speech = null, doubt = false, noSpeech = null, sure = null } = sound;
  const plain = plainly(text);
  const words = plain.split(" ").filter(Boolean);
  // Four seconds of speech do not come to "Thank you.": then Whisper did not hear what the detector heard.
  const unlikely = doubt || noSpeech >= 0.6 || (sure !== null && sure <= -1) || (speech !== null && speech >= 2.5 && words.length < 1.2 * speech);
  if (INVENTED.test(plain) && unlikely) return none("made up");
  const times = timesOver(words);
  if (times >= 4 && (unlikely || times >= 12 || (speech !== null && words.length > 7 * Math.max(speech, 0.5)))) return none("over and over");
  if (sure !== null && sure <= -1 && (doubt || noSpeech >= 0.5)) return none("a guess");
  if (doubt && (sure !== null ? sure < SURE : words.length < 3)) return none("a guess");
  return { text, why: "", noted };
}

/** The same for each stretch of Whisper's answer that came with its own figures: { text, segments, why, noted }. */
export function heardWords(reply, sound = {}, isNoted) {
  const figure = (value) => (Number.isFinite(value) ? value : undefined);
  const segments = Array.isArray(reply.segments) ? reply.segments : [];
  if (!segments.length || !segments.some((one) => String(one.text || "").trim())) return { ...wordsOnly(reply.text, sound, isNoted), segments };
  // Seconds of speech are of the whole recording, so they say something about a stretch only where there is one.
  const own = segments.length === 1 ? sound : { ...sound, speech: null };
  const looked = segments.map((one) => ({ one, made: wordsOnly(one.text, { ...own, noSpeech: figure(one.no_speech_prob), sure: figure(one.avg_logprob) }, isNoted) }));
  const kept = looked.filter(({ made }) => made.text);
  const noted = looked.some(({ made }) => made.noted);
  if (looked.every(({ one, made }) => made.text === String(one.text || "").replace(/\s+/g, " ").trim())) {
    // Nothing taken out: the words as they came. All of it together can still be the same thing over and over.
    const whole = wordsOnly(reply.text, sound, isNoted);
    return { ...whole, segments: whole.text ? segments : [], noted: whole.noted || noted };
  }
  // The times of single words no longer fit a stretch that lost some of them.
  return {
    text: kept.map(({ made }) => made.text).join(" "), noted, why: kept.length ? "" : looked.find(({ made }) => made.why)?.made.why || "",
    segments: kept.map(({ one, made }) => (made.text === String(one.text).replace(/\s+/g, " ").trim() ? one : { ...one, text: made.text, words: [] })),
  };
}

/** Whether a line has anything in it to make a card of: not "hm", "uh" and the like alone. */
export const saysSomething = (text) => !/^(?:h+m+|u+h+m*|u+m+|e+r+m*|a+h+|o+h+|m+)(?: (?:h+m+|u+h+m*|u+m+|e+r+m*|a+h+|o+h+|m+))*$/.test(plainly(String(text || ""))) && plainly(String(text || "")) !== "";
