/** A provider page's own analysis of what it plays, checked on its way in. */

/** Bands of a frame, from 20 Hz to 20 kHz. */
const BANDS = 48;

export interface PageSpectrum {
  bands: number[];
  peak: number;
  /** When it is heard, on the wall clock. */
  atMs: number;
}

/** The page can post anything, so a frame is taken only when all of it makes sense. */
export function pageSpectrum(data: unknown, now: number): PageSpectrum | null {
  if (!data || typeof data !== "object") return null;
  const { bands, peak, atMs } = data as Record<string, unknown>;
  if (typeof peak !== "number" || !Number.isFinite(peak) || peak < 0) return null;
  if (!Array.isArray(bands) || bands.length !== BANDS) return null;
  for (const db of bands) if (!Number.isFinite(db) || db < -100 || db > 0) return null;
  const near = typeof atMs === "number" && Number.isFinite(atMs) && atMs >= now - 250 && atMs <= now + 1000;
  return { bands, peak, atMs: near ? atMs : now };
}
