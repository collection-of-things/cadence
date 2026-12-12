import { describe, expect, it } from "vitest";
import { cleanLrc, fromLyricResponse, parseYrc, songsFrom } from "../src/lyrics/netease.js";

// Trimmed from a real /song/lyric/v1 response.
const CREDITS = [
  '{"t":0,"c":[{"tx":"作词: "},{"tx":"Freddie Mercury"}]}',
  '{"t":25,"c":[{"tx":"作曲: "},{"tx":"Freddie Mercury"}]}',
  '{"t":75,"c":[{"tx":"制作人: "},{"tx":"Roy Thomas Baker"},{"tx":"/"},{"tx":"Queen"}]}',
];
const LRC = [...CREDITS, "[00:00.100]", "[00:00.136]Is this the real life", "[00:03.872]Is this just fantasy"].join("\n");
const YRC = [
  ...CREDITS,
  "[180,3180](180,450,0)Is (630,360,0)this (990,330,0)the (1320,900,0)real (2220,1140,0)life",
  "[3840,2820](3840,480,0)Is (4320,360,0)this (4680,390,0)just (5070,1590,0)fantasy",
].join("\n");

describe("NetEase lyrics", () => {
  it("reads word timing and skips the credit rows", () => {
    const lines = parseYrc(YRC);
    expect(lines).toHaveLength(2);
    expect(lines?.[0]).toEqual({
      startMs: 180,
      endMs: 3360,
      words: [
        { text: "Is ", startMs: 180, endMs: 630 },
        { text: "this ", startMs: 630, endMs: 990 },
        { text: "the ", startMs: 990, endMs: 1320 },
        { text: "real ", startMs: 1320, endMs: 2220 },
        { text: "life", startMs: 2220, endMs: 3360 },
      ],
    });
  });

  it("keeps parentheses inside a word's text", () => {
    expect(parseYrc("[0,900](0,300,0)(oh (300,600,0)no)")?.[0]?.words.map((w) => w.text)).toEqual(["(oh ", "no)"]);
  });

  it("drops the credits, old style and new, from the LRC", () => {
    expect(cleanLrc(LRC)).toBe("[00:00.100]\n[00:00.136]Is this the real life\n[00:03.872]Is this just fantasy");
    expect(cleanLrc("[00:00.00] 作词 : Max Martin\n[00:00.50]作曲：X\n[00:01.00]Real line")).toBe("[00:01.00]Real line");
  });

  it("returns the LRC with the word timing", () => {
    const got = fromLyricResponse({ lrc: { lyric: LRC }, yrc: { lyric: YRC } });
    expect(got).toMatchObject({ synced: true, source: "netease", text: cleanLrc(LRC) });
    expect(got?.lines).toHaveLength(2);
  });

  it("builds line stamps from the words when the LRC is missing", () => {
    expect(fromLyricResponse({ yrc: { lyric: YRC } })?.text).toBe("[00:00.18]Is this the real life\n[00:03.84]Is this just fantasy");
  });

  it("reports instrumentals and no lyrics", () => {
    expect(fromLyricResponse({ pureMusic: true, lrc: { lyric: "[00:00.00]纯音乐，请欣赏" } })).toMatchObject({ instrumental: true });
    expect(fromLyricResponse({ nolyric: true })).toBeNull();
    expect(fromLyricResponse({ lrc: { lyric: CREDITS.join("\n") } })).toBeNull();
  });

  it("keeps plain text plain", () => {
    expect(fromLyricResponse({ lrc: { lyric: "Is this the real life" } })).toEqual({ text: "Is this the real life", synced: false, source: "netease" });
  });

  it("reads songs from a search response", () => {
    expect(songsFrom({ result: { songs: [{ id: 1, name: "A" }, { name: "no id" }] } })).toEqual([{ id: 1, name: "A" }]);
    expect(songsFrom({ code: 400 })).toEqual([]);
  });
});
