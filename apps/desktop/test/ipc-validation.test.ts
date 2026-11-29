import { describe, expect, it } from "vitest";
import { parseLyricsRequest, parsePlaybackCommand } from "../src/ipc-validation.js";

// Every PlaybackCommand kind the UI can send must parse here — a missing
// case silently swallows the command (the ReplayGain toggle regressed
// this way once).
describe("parsePlaybackCommand", () => {
  it("accepts setReplayGain with a boolean", () => {
    const r = parsePlaybackCommand({ kind: "setReplayGain", enabled: true });
    expect(r._tag).toBe("ok");
    if (r._tag === "ok") {
      expect(r.value).toEqual({ kind: "setReplayGain", enabled: true });
    }
  });

  it("rejects setReplayGain with a non-boolean", () => {
    const r = parsePlaybackCommand({ kind: "setReplayGain", enabled: "yes" });
    expect(r._tag).toBe("err");
  });

  it("accepts setFidelityMode with a boolean", () => {
    const r = parsePlaybackCommand({ kind: "setFidelityMode", enabled: false });
    expect(r._tag).toBe("ok");
  });
});

describe("parseLyricsRequest", () => {
  const good = { route: "apple-musickit", catalogId: "123", title: "Song", artists: ["A", "B"], album: "LP", durationMs: 1000 };

  it("accepts a lookup", () => {
    const r = parseLyricsRequest(good);
    expect(r._tag).toBe("ok");
    if (r._tag === "ok") expect(r.value).toEqual(good);
  });

  it("rejects bad shapes", () => {
    for (const bad of [
      null,
      { ...good, route: "nope" },
      { ...good, title: "" },
      { ...good, artists: "A" },
      { ...good, artists: [1] },
      { ...good, durationMs: -1 },
      { ...good, durationMs: Number.NaN },
      { ...good, catalogId: "" },
      { ...good, title: "x".repeat(501) },
    ]) {
      expect(parseLyricsRequest(bad)._tag).not.toBe("ok");
    }
  });
});
