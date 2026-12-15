import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync, copyFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { spawnSync } from "node:child_process";
import { test, expect } from "vitest";

test("launches without the parent Electron app's environment", () => {
  const dir = mkdtempSync(join(tmpdir(), "cadence-launch-"));
  try {
    mkdirSync(join(dir, "scripts"));
    mkdirSync(join(dir, "node_modules", "electron"), { recursive: true });
    copyFileSync(join(import.meta.dirname, "../scripts/launch.mjs"), join(dir, "scripts", "launch.mjs"));
    writeFileSync(join(dir, "node_modules", "electron", "index.js"), `module.exports = ${JSON.stringify(process.execPath)};`);
    writeFileSync(join(dir, "index.js"), `require('fs').writeFileSync('result.json', JSON.stringify({ node: process.env.ELECTRON_RUN_AS_NODE, desktop: process.env.CHROME_DESKTOP, kept: process.env.CADENCE_LAUNCH_TEST, args: process.argv.slice(2) }));`);
    const result = spawnSync(process.execPath, [join(dir, "scripts", "launch.mjs"), "--test-argument"], {
      cwd: dir,
      env: { ...process.env, ELECTRON_RUN_AS_NODE: "1", CHROME_DESKTOP: "other.desktop", CADENCE_LAUNCH_TEST: "kept", CADENCE_VMP_AUTO_SIGN: "0" },
      encoding: "utf8",
    });
    expect(result.status, result.stderr).toBe(0);
    expect(JSON.parse(readFileSync(join(dir, "result.json"), "utf8"))).toEqual({ kept: "kept", args: ["--test-argument"] });
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});

test("dev launch attempts signing first, tolerates failure and respects the opt-out", () => {
  const root = mkdtempSync(join(tmpdir(), "cadence-launch-"));
  const dir = join(root, "apps", "desktop");
  try {
    mkdirSync(join(root, "scripts"));
    mkdirSync(join(dir, "scripts"), { recursive: true });
    mkdirSync(join(dir, "node_modules", "electron"), { recursive: true });
    copyFileSync(join(import.meta.dirname, "../scripts/launch.mjs"), join(dir, "scripts", "launch.mjs"));
    // Exercise the signing path on Linux CI without preparing a macOS app bundle.
    writeFileSync(join(dir, "run.mjs"), `Object.defineProperty(process, "platform", { value: "win32" }); await import("./scripts/launch.mjs");`);
    writeFileSync(join(root, "scripts", "vmp-sign.mjs"), `console.log("sign", process.argv[2]); process.exitCode = 1;`);
    writeFileSync(join(dir, "node_modules", "electron", "index.js"), `module.exports = ${JSON.stringify(process.execPath)};`);
    writeFileSync(join(dir, "index.js"), `console.log("launched");`);
    const run = (auto: string) => spawnSync(process.execPath, ["run.mjs"], {
      cwd: dir, env: { ...process.env, CADENCE_VMP_AUTO_SIGN: auto }, encoding: "utf8", timeout: 5000,
    });
    const failed = run("1");
    expect(failed.status, failed.stderr).toBe(0);
    expect(failed.stdout.trim().split(/\r?\n/)).toEqual(["sign --auto", "launched"]);
    expect(failed.stderr).toContain("pnpm vmp:sign");
    expect(run("0").stdout.trim()).toBe("launched");
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
});
