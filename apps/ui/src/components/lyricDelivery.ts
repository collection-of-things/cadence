import { wordWeight, type Line, type Word } from './lyricLines';

export interface Delivery {
  /** 0 for spacious passages, 1 for rapid ones. */
  speed: number;
  /** A word held longer than its neighbours, independent of absolute tempo. */
  accent: number;
}

const unit = (n: number) => Math.min(1, Math.max(0, n));
const median = (samples: number[]) => {
  samples.sort((a, b) => a - b);
  const i = samples.length >> 1;
  return (samples[i]! + samples[samples.length - 1 - i]!) / 2;
};

/** Read the local vocal rhythm once, including across line breaks. A seek
 * into a phrase gets the same accents as playing through from the start. */
export function lyricDelivery(lines: Line[]): Map<Word, Delivery> {
  const out = new Map<Word, Delivery>();
  for (const voice of ['words', 'bg'] as const) {
    const words = lines.flatMap(line => line[voice] ?? []);
    const samples = words.map(w => {
      const letters = [...w.text.replace(/[^\p{L}\p{N}]/gu, '')].length;
      const duration = w.end - w.start;
      return letters && duration >= 60 ? duration / wordWeight(letters) : 0;
    });
    let lastAccent = -Infinity;
    words.forEach((w, i) => {
      const nearby: number[] = [];
      const intervals: number[] = [];
      for (let j = Math.max(0, i - 4); j <= Math.min(i + 4, words.length - 1); j++) {
        if (Math.abs(words[j]!.start - w.start) > 2600) continue;
        if (j !== i && samples[j]) nearby.push(samples[j]!);
        const next = words[j + 1];
        if (next) {
          const interval = next.start - words[j]!.start;
          if (interval > 0 && interval < 1200) intervals.push(interval);
        }
      }
      const pace = intervals.length ? median(intervals) : Math.max(w.end - w.start, 380);
      const speed = unit((380 - pace) / 220);
      const contrast = nearby.length >= 3 ? samples[i]! / median(nearby) : 0;
      const accent = w.start >= lastAccent && w.start - lastAccent < 450 ? 0
        : unit((contrast - 1.35) / 0.95) * unit((w.end - w.start - 260) / 160);
      if (accent > 0.2) lastAccent = w.start;
      out.set(w, { speed, accent });
    });
  }
  return out;
}
