/** Songs that load slowly, as a streamed one does. */

import { execFileSync } from "node:child_process";
import { closeSync, constants, openSync, readdirSync, renameSync, rmSync } from "node:fs";
import { join } from "node:path";

export function audioFiles(dir) {
  return readdirSync(dir, { recursive: true }).filter((f) => /\.(flac|mp3|wav|ogg|m4a)$/i.test(f)).map((f) => join(dir, f));
}

/**
 * Makes the next start of `file` hang: opening a named pipe waits for a writer. The returned
 * function puts the file back and lets the start go on.
 */
export function holdStart(file) {
  renameSync(file, `${file}.real`);
  execFileSync("mkfifo", [file]);
  return () => {
    renameSync(file, `${file}.pipe`);
    renameSync(`${file}.real`, file);
    try {
      closeSync(openSync(`${file}.pipe`, constants.O_WRONLY | constants.O_NONBLOCK));
    } catch (err) {
      if (err.code !== "ENXIO") throw err; // nothing had opened it yet
    }
    rmSync(`${file}.pipe`);
  };
}
