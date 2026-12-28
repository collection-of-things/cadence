/** What flows do in Cadence again and again, on top of the plain inspect client. */

import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { NativeClient, sleep } from "./client.mjs";

export const isPlayButton = (n) => n.key?.endsWith("-play") && /^Play /.test(n.name ?? "");
export const playing = (tree) => tree.byKey("docked-play")?.name === "Pause";
export const paused = (tree) => tree.byKey("docked-play")?.name === "Play";
export const current = (tree) => tree.byKey(/^docked-open-/)?.key;
export const trackRows = (tree) => tree.nodes.filter((n) => n.role === "row" && n.key?.startsWith("track-"));
export const cards = (tree) =>
  tree.nodes.filter((n) => n.role === "button" && /^Open /.test(n.name ?? "") && !n.key?.startsWith("docked-"));

const SERVICES = { apple: "1", youtube: "2", local: "3" };
/** The service the sidebar says is open. */
export const openService = (tree) => /^Music service: ([^,]+)/.exec(tree.byKey("side-switcher")?.name ?? "")?.[1];

export class App extends NativeClient {
  /** Opens a music service ("apple", "youtube", "local") by its shortcut; `navigate` covers the menu. */
  async service(name) {
    await this.key(SERVICES[name], process.platform === "darwin" ? { cmd: true } : { ctrl: true });
  }

  /** Opens the local library and a sidebar page of it. */
  async local(page = "songs") {
    await this.service("local");
    await this.page(page);
  }

  /** Tells the made-up services of an app started with `fake` to do something. */
  async fake(command, body = {}) {
    const file = join(this.session.userData, "fake-services.json");
    for (let i = 0; !existsSync(file) && i < 400; i += 1) await sleep(25);
    const { port } = JSON.parse(readFileSync(file, "utf8"));
    const said = await (await fetch(`http://127.0.0.1:${port}/${command}`, { method: "POST", body: JSON.stringify(body) })).json();
    if (said.error) throw new Error(`stand-in services, ${command}: ${said.error}`);
    return said;
  }

  /** Opens YouTube Music signed in, with the listener's own half of it left to the fake. */
  async signedInToYouTube() {
    await this.service("youtube");
    await this.until("the YouTube Music sidebar", (t) => t.byKey("sidebar-signin"), 15_000);
    await this.fake("signedInAlready");
    // A background shelf continuation may already pick up the new cookie and dismiss the button.
    if ((await this.tree()).byKey("sidebar-signin")) {
      await this.click("sidebar-signin").catch(() => {});
    }
    await this.until("the account", (t) => t.byKey("side-row-liked") && !t.byKey("sidebar-signin"), 15_000);
  }

  async page(name) {
    await this.click(`side-row-${name}`);
  }

  async songs(atLeast = 1) {
    await this.local("songs");
    return this.until(`${atLeast} songs`, (t) => {
      const plays = t.nodes.filter(isPlayButton);
      return plays.length >= atLeast && plays;
    });
  }

  /** Plays the nth song on the Songs page and leaves it paused or playing. */
  async play(nth = 0, { pause = false } = {}) {
    const songs = await this.songs(nth + 1);
    await this.click(songs[nth].key);
    const track = await this.until("playback to start", (t) => playing(t) && current(t));
    if (pause) {
      await this.click("docked-play");
      await this.until("playback to pause", paused);
    }
    return track;
  }

  /** Scrolls the page until `key` is clear of the player, which lies over its foot. */
  async reveal(key) {
    for (let i = 0; i < 40; i += 1) {
      const tree = await this.settled();
      const [, y, , h] = tree.element(key)?.rect ?? [0, Infinity, 0, 0];
      const foot = tree.element("docked-playerbar")?.rect[1] ?? tree.viewport[1];
      if (y > 90 && y + h < foot) return;
      const [width, height] = tree.viewport;
      await this.input({ type: "wheel", x: width / 2, y: height / 2, dx: 0, dy: y > 90 ? -120 : 120 });
    }
    throw new Error(`${key} does not come into view`);
  }

  /** Types into a field after emptying it. */
  async replace(target, text) {
    await this.click(target);
    await this.key("a", { cmd: true });
    await this.key("Backspace");
    if (text) await this.input({ type: "type", text });
  }
}
