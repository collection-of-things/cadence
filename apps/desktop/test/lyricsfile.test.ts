import { describe, expect, it } from "vitest";
import { parseLyricsfile } from "../src/lyrics/lyricsfile.js";

describe("parseLyricsfile", () => {
  it("reads lines and words in every quoting style", () => {
    const lines = parseLyricsfile(`version: '1.0'
lines:
- text: '''Cause I''m here'
  start_ms: 1000
  end_ms: 2000
  words:
  - text: '''Cause '
    start_ms: 1000
    end_ms: 1400
  - text: "I\\u2019m "
    start_ms: 1400
    end_ms: 1700
  - text: here
    start_ms: 1700
    end_ms: 2000
- text: '채영이가 '
  start_ms: 3000
  words:
  - text: '채영'
    start_ms: 3000
  - text: '이가 '
    start_ms: 3300
    end_ms: 3600
plain: |-
  'Cause I'm here
`);
    expect(lines).toEqual([
      {
        startMs: 1000,
        endMs: 2000,
        words: [
          { text: "'Cause ", startMs: 1000, endMs: 1400 },
          { text: "I’m ", startMs: 1400, endMs: 1700 },
          { text: "here", startMs: 1700, endMs: 2000 },
        ],
      },
      {
        startMs: 3000,
        endMs: 3600,
        words: [
          // A word with no end runs until the next one starts.
          { text: "채영", startMs: 3000, endMs: 3300 },
          { text: "이가 ", startMs: 3300, endMs: 3600 },
        ],
      },
    ]);
  });

  it("folds a quoted value that wraps onto the next row", () => {
    const lines = parseLyricsfile(`lines:
- text: "a long
    line"
  start_ms: 0
  words:
  - text: 'a long
      line'
    start_ms: 0
    end_ms: 10
`);
    expect(lines?.[0]?.words[0]?.text).toBe("a long line");
  });

  it("returns null unless every sung line has word timing", () => {
    expect(
      parseLyricsfile(`lines:
- text: 'timed'
  start_ms: 0
  words:
  - text: 'timed'
    start_ms: 0
    end_ms: 5
- text: 'only a line'
  start_ms: 10
`),
    ).toBeNull();
    expect(parseLyricsfile("lines: []\n")).toBeNull();
  });
});
