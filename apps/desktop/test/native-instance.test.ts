import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { activateNativeInstance } from "../src/native-instance.js";

const token = Buffer.from("0123456789abcdef");

describe("activateNativeInstance", () => {
  let profile: string;
  let address: string;
  let server: Server | undefined;

  const writeLock = (): void => {
    writeFileSync(
      join(profile, "cadence-native-instance.lock"),
      Buffer.concat([Buffer.from("cadence-instance"), token, Buffer.from(address)]),
    );
  };

  beforeEach(() => {
    profile = mkdtempSync(join(tmpdir(), "cadence-native-"));
    address = process.platform === "win32" ? `\\\\.\\pipe\\${profile}` : join(profile, "app.sock");
  });
  afterEach(() => {
    server?.close();
    server = undefined;
    rmSync(profile, { recursive: true, force: true });
  });

  it("starts normally when no native app ever used the profile", async () => {
    expect(await activateNativeInstance(profile)).toBe(false);
  });

  it("starts normally over the lock a native app left behind", async () => {
    writeLock();
    expect(await activateNativeInstance(profile)).toBe(false);
  });

  it("starts normally when the lock file is damaged", async () => {
    writeFileSync(join(profile, "cadence-native-instance.lock"), "nonsense");
    expect(await activateNativeInstance(profile)).toBe(false);
  });

  it("hands over to a running native app", async () => {
    const received = new Promise<string>((resolve) => {
      server = createServer((socket) => {
        const chunks: Buffer[] = [];
        socket.on("data", (chunk: Buffer) => chunks.push(chunk));
        socket.on("end", () => resolve(Buffer.concat(chunks).toString()));
      });
    });
    await new Promise<void>((resolve) => server?.listen(address, resolve));
    writeLock();
    expect(await activateNativeInstance(profile)).toBe(true);
    expect(await received).toBe("CDNCACT10123456789abcdef");
  });
});
