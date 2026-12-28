/** Made-up songs for the liquid of Now Playing: one whose every beat is known, and one without any. */

const RATE = 44_100;
export const BPM = 120;
export const FIRST_BEAT_MS = 250;

/** A 16-bit mono WAV file. */
function wav(samples) {
  const data = Buffer.alloc(44 + samples.length * 2);
  data.write("RIFF", 0);
  data.writeUInt32LE(36 + samples.length * 2, 4);
  data.write("WAVEfmt ", 8);
  data.writeUInt32LE(16, 16);
  data.writeUInt16LE(1, 20);
  data.writeUInt16LE(1, 22);
  data.writeUInt32LE(RATE, 24);
  data.writeUInt32LE(RATE * 2, 28);
  data.writeUInt16LE(2, 32);
  data.writeUInt16LE(16, 34);
  data.write("data", 36);
  data.writeUInt32LE(samples.length * 2, 40);
  samples.forEach((sample, i) => data.writeInt16LE(Math.round(Math.tanh(sample) * 30_000), 44 + i * 2));
  return data;
}

/** The first `seconds` of such a file. */
export function cutTo(song, seconds) {
  const cut = Buffer.from(song.subarray(0, 44 + seconds * RATE * 2));
  cut.writeUInt32LE(cut.length - 8, 4);
  cut.writeUInt32LE(cut.length - 44, 40);
  return cut;
}

/** The same every time, so a failure can be repeated. */
function noise() {
  let seed = 1;
  return () => ((seed = (seed * 48_271) % 2_147_483_647) / 2_147_483_647) * 2 - 1;
}

const chord = (t) => [220, 261.6, 329.6].reduce((sum, hz) => sum + 0.05 * Math.sin(2 * Math.PI * hz * t), 0);

/** What falls beside the beat, by the beat of four bars it comes after, and how far on the way to the next. */
const STRAYS = { 2: [[0.75, "snare"]], 3: [[0.25, "hat"], [0.75, "hat"]], 5: [[0.75, "kick"]], 7: [[0.25, "snare"], [0.75, "snare"]], 9: [[0.25, "hat"], [0.75, "hat"]], 11: [[0.75, "snare"]], 15: [[0.75, "snare"]] };

/** Whether nothing at all is struck on a beat. */
export const isMissing = (beat) => beat >= 16 && [10, 13, 14].includes(beat % 16);

/** Noise without its low end, as cymbals and the beater of a kick have it. */
function hiss(random) {
  let [last, before] = [0, 0];
  return () => {
    const now = random();
    const high = (now - 2 * last + before) / 2;
    [before, last] = [last, now];
    return high;
  };
}

/**
 * Kick on one and three, snare on two and four, hats in between, over a held chord. From the fifth bar on it
 * is played as songs are: in every fourth bar the drums are silent on two beats and in the third a kick is left out, and
 * snares, kicks and hats as loud as the ones on the beat fall beside it. Who nods to it nods evenly on.
 */
export function drumSong(seconds) {
  const random = noise();
  const treble = hiss(random);
  const samples = Float32Array.from({ length: seconds * RATE }, (_, i) => chord(i / RATE));
  const add = (atMs, ms, sound) => {
    const from = Math.round((atMs / 1000) * RATE);
    for (let i = 0; i < (ms / 1000) * RATE && from + i < samples.length; i += 1) samples[from + i] += sound(i / RATE);
  };
  const beatMs = 60_000 / BPM;
  const kick = (t) =>
    0.9 * Math.sin(2 * Math.PI * (50 * t + 3 * (1 - Math.exp(-38 * t)))) * Math.exp(-t / 0.07) + 0.3 * treble() * Math.exp(-t / 0.006);
  const snare = (t) => 0.5 * random() * Math.exp(-t / 0.05) + 0.5 * Math.sin(2 * Math.PI * 190 * t) * Math.exp(-t / 0.05);
  const hat = (t) => 0.2 * treble() * Math.exp(-t / 0.014);
  const loudHat = (t) => 0.6 * treble() * Math.exp(-t / 0.03);
  for (let beat = 0; FIRST_BEAT_MS + beat * beatMs < seconds * 1000; beat += 1) {
    const at = FIRST_BEAT_MS + beat * beatMs;
    if (!isMissing(beat)) add(at, beat % 2 === 0 ? 250 : 200, beat % 2 === 0 ? kick : snare);
    for (const [share, sound] of beat < 16 ? [] : (STRAYS[beat % 16] ?? [])) add(at + share * beatMs, 200, { snare, kick, hat: loudHat }[sound]);
    add(at + beatMs / 2, 50, hat);
  }
  return wav(samples);
}

/** Chords that swell into each other, where a beat could only be made up. */
export function stillSong(seconds) {
  return wav(Float32Array.from({ length: seconds * RATE }, (_, i) => chord(i / RATE) * (1.6 + Math.sin(i / RATE / 1.7) + 0.5 * Math.sin(i / RATE / 0.61))));
}

/** How far a moment of the song is from its nearest beat. */
export function offBeatMs(songMs) {
  const beats = ((songMs - FIRST_BEAT_MS) * BPM) / 60_000;
  return (beats - Math.round(beats)) * (60_000 / BPM);
}

/** Which beat of the song is nearest to a moment of it. */
export const beatAt = (songMs) => Math.round(((songMs - FIRST_BEAT_MS) * BPM) / 60_000);
