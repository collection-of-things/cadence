import { afterEach, describe, expect, it, vi } from "vitest";
import { REACHABILITY_PROBE } from "../src/adapters/providers/apple-musickit.js";

// apple-musickit reaches ProviderSession, which imports electron; the probe never uses it.
vi.mock("electron", () => ({ session: {}, BrowserWindow: class {}, webContents: {} }));

/** Runs the page-side probe with the given browser network state. */
function runProbe(onLine: boolean, fetchImpl: () => Promise<unknown>): Promise<string> {
  vi.stubGlobal("navigator", { onLine });
  vi.stubGlobal("fetch", vi.fn(fetchImpl));
  return (0, eval)(REACHABILITY_PROBE) as Promise<string>;
}

describe("Apple Music reachability probe", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it("reports offline when the browser has no network", async () => {
    await expect(runProbe(false, async () => ({}))).resolves.toBe("offline");
  });

  it("reports offline when the request fails outright", async () => {
    await expect(runProbe(true, async () => { throw new TypeError("Failed to fetch"); })).resolves.toBe("offline");
  });

  it("reports online when Apple answers", async () => {
    await expect(runProbe(true, async () => ({ type: "opaque" }))).resolves.toBe("online");
  });

  it("calls a slow answer unknown rather than blaming the network", async () => {
    vi.useFakeTimers();
    const result = runProbe(true, () => new Promise(() => {}));
    await vi.advanceTimersByTimeAsync(700);
    await expect(result).resolves.toBe("unknown");
  });
});
