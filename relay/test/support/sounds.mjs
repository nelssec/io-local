// Made-up sound for the tests: 16 kHz, one channel. The same each time, so a test that passes goes on passing.
const RATE = 16000;
let seed = 1;
const chance = () => {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return seed / 2 ** 32;
};
const hiss = () => chance() + chance() + chance() + chance() - 2;
const made = (seconds, at) => Array.from({ length: Math.round(seconds * RATE) }, (_unused, i) => at(i / RATE, i));

export const silence = (seconds) => made(seconds, () => hiss() * 6);
export const tone = (seconds, pitch = 440, level = 6000) => made(seconds, (t) => Math.sin(2 * Math.PI * pitch * t) * level);

/** Several of them at once, as long as the longest. */
export function mixed(...sounds) {
  return Array.from({ length: Math.max(...sounds.map((one) => one.length)) }, (_unused, i) => sounds.reduce((sum, one) => sum + (one[i] || 0), 0));
}

function struck(seconds, level, every, ring) {
  const out = silence(seconds);
  for (let t = 0.1; t < seconds - 0.05; t += every()) {
    const from = Math.round(t * RATE);
    const loud = level * (0.5 + chance() / 2);
    for (let i = 0; i < 400 && from + i < out.length; i += 1) out[from + i] += hiss() * loud * Math.exp(-i / ring);
  }
  return out;
}
export const taps = (seconds, level) => struck(seconds, level, () => 0.25 + chance() * 0.5, 30);
export const keys = (seconds, level) => struck(seconds, level, () => 0.06 + chance() * 0.14, 50);

/** A car: nearly all of it under 100 Hz. */
export function rumble(seconds, level) {
  let [slow, slower] = [0, 0];
  return made(seconds, () => {
    slow += (hiss() - slow) * 0.02;
    slower += (slow - slower) * 0.02;
    return slower * level * 25 + hiss() * level * 0.01;
  });
}
export const cough = (seconds) => made(seconds, (t) => hiss() * 5000 * Math.exp(-(t % 0.6) * 9));

/** Vowels at a pitch, [[seconds, pitch], ...], with a hiss of a consonant before each and quiet after the last. */
export function voice(vowels, level) {
  const out = silence(0.1);
  for (const [seconds, pitch] of vowels) {
    out.push(...made(0.05, () => hiss() * level * 0.15));
    out.push(...made(seconds, (t) => {
      const swell = Math.min(1, t / 0.03, (seconds - t) / 0.05);
      let sum = 0;
      for (let part = 1; part * pitch < 3500; part += 1) sum += Math.sin(2 * Math.PI * pitch * part * (t + 0.004 * Math.sin(5 * t))) / (1 + Math.abs(part * pitch - 600) / 300);
      return sum * swell * level * 0.5;
    }));
  }
  out.push(...silence(0.5));
  return out;
}

export function wavOf(samples) {
  const file = Buffer.alloc(44 + samples.length * 2);
  file.write("RIFF", 0); file.writeUInt32LE(36 + samples.length * 2, 4); file.write("WAVEfmt ", 8);
  file.writeUInt32LE(16, 16); file.writeUInt16LE(1, 20); file.writeUInt16LE(1, 22);
  file.writeUInt32LE(RATE, 24); file.writeUInt32LE(RATE * 2, 28); file.writeUInt16LE(2, 32); file.writeUInt16LE(16, 34);
  file.write("data", 36); file.writeUInt32LE(samples.length * 2, 40);
  samples.forEach((one, i) => file.writeInt16LE(Math.max(-32768, Math.min(32767, Math.round(one))), 44 + i * 2));
  return file;
}
