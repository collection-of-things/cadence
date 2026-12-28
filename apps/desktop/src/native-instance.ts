import { readFileSync } from "node:fs";
import { connect } from "node:net";
import { join } from "node:path";

// Written by native/crates/system/src/instance.rs: magic, token, socket address.
const LOCK_FILE = "cadence-native-instance.lock";
const LOCK_MAGIC = "cadence-instance";
const ACTIVATE_MAGIC = "CDNCACT1";
const ADDRESS_AT = LOCK_MAGIC.length + 16;
const CONNECT_TIMEOUT_MS = 1_000;

/**
 * Asks a native Cadence that has this profile open to show itself. Both apps
 * write the same files, so this one must not start when that returns true.
 * The lock file outlives the process: only an answering socket counts.
 */
export async function activateNativeInstance(userData: string): Promise<boolean> {
  let lock: Buffer;
  try {
    lock = readFileSync(join(userData, LOCK_FILE));
  } catch {
    return false;
  }
  if (lock.length <= ADDRESS_AT || lock.toString("latin1", 0, LOCK_MAGIC.length) !== LOCK_MAGIC) {
    return false;
  }
  const token = lock.subarray(LOCK_MAGIC.length, ADDRESS_AT);
  const address = lock.toString("utf8", ADDRESS_AT);

  return new Promise((resolve) => {
    const socket = connect(address);
    const finish = (running: boolean): void => {
      socket.destroy();
      resolve(running);
    };
    socket.setTimeout(CONNECT_TIMEOUT_MS, () => finish(false));
    socket.on("error", () => finish(false));
    socket.on("connect", () => {
      socket.end(Buffer.concat([Buffer.from(ACTIVATE_MAGIC), token]), () => finish(true));
    });
  });
}
