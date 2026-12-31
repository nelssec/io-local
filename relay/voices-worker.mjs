// The part of voices.mjs that does the listening, in a thread of its own so the relay stays free to answer:
// Silero VAD finds where in a recording somebody speaks, and a speaker model turns speech into the numbers
// one voice is told from another by. Both run on the processor, never on the graphics card.
import { parentPort, workerData } from "node:worker_threads";
import { createRequire } from "node:module";
import { clearer } from "./nonspeech.mjs";

const RATE = 16000;
const WINDOW = 512;
let vad;
let extractor;
// The second look, for a recording the first found no speech in: the same model, sooner satisfied, on a copy without
// the rumble. Made when it is first needed.
let harder;
let detector;

try {
  const sherpa = createRequire(import.meta.url)("sherpa-onnx-node");
  detector = (threshold) => new sherpa.Vad({
    sileroVad: { model: workerData.vad, threshold, minSilenceDuration: 0.25, minSpeechDuration: 0.25, windowSize: WINDOW, maxSpeechDuration: 20 },
    sampleRate: RATE, numThreads: 1, provider: "cpu", debug: false,
  }, 120);
  vad = detector(0.5);
  extractor = new sherpa.SpeakerEmbeddingExtractor({ model: workerData.speaker, numThreads: workerData.threads, debug: false, provider: "cpu" });
  parentPort.postMessage({ started: true, dim: extractor.dim });
} catch (error) {
  parentPort.postMessage({ started: false, error: String(error.message || error).split("\n")[0].slice(0, 300) });
}

// The 16 kHz mono 16-bit WAV that ffmpeg writes, as numbers from -1 to 1.
function samplesOf(wav) {
  const bytes = Buffer.from(wav.buffer, wav.byteOffset, wav.byteLength);
  const start = bytes.indexOf("data") + 8;
  if (start < 8) return new Float32Array(0);
  const count = Math.floor((bytes.length - start) / 2);
  const samples = new Float32Array(count);
  for (let i = 0; i < count; i += 1) samples[i] = bytes.readInt16LE(start + i * 2) / 32768;
  return samples;
}

// Where somebody speaks, as [start, end] in seconds.
function speech(vad, samples) {
  vad.reset();
  for (let at = 0; at + WINDOW <= samples.length; at += WINDOW) vad.acceptWaveform(samples.subarray(at, at + WINDOW));
  vad.flush();
  const found = [];
  while (!vad.isEmpty()) {
    const segment = vad.front(false);
    found.push([segment.start / RATE, (segment.start + segment.samples.length) / RATE]);
    vad.pop();
  }
  return found;
}

// One voiceprint for the stretches given, taken together and as they were recorded.
function embed(samples, spans) {
  const cuts = spans.map(([from, to]) => samples.subarray(Math.max(0, Math.round(from * RATE)), Math.min(samples.length, Math.round(to * RATE))));
  const together = new Float32Array(cuts.reduce((sum, cut) => sum + cut.length, 0));
  let at = 0;
  for (const cut of cuts) {
    together.set(cut, at);
    at += cut.length;
  }
  if (together.length < RATE / 2) return null;
  const stream = extractor.createStream();
  stream.acceptWaveform({ sampleRate: RATE, samples: together });
  stream.inputFinished();
  return new Float32Array(extractor.compute(stream, false));
}

parentPort.on("message", ({ id, op, wav, groups }) => {
  try {
    const samples = samplesOf(wav);
    if (op === "speech") parentPort.postMessage({ id, spans: speech(vad, samples) });
    else if (op === "again") parentPort.postMessage({ id, spans: speech(harder ??= detector(0.3), clearer(samples)) });
    else parentPort.postMessage({ id, prints: groups.map((spans) => embed(samples, spans)) });
  } catch (error) {
    parentPort.postMessage({ id, error: String(error.message || error).split("\n")[0].slice(0, 300) });
  }
});
