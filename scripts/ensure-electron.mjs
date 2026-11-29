// Ensures Electron's runtime binary is downloaded.
//
// Bun does not run the lifecycle script of a `github:` dependency, so the
// `postinstall` entry in package.json runs Electron's own installer instead.
// It is idempotent: an existing dist/ short-circuits, and install.js reuses
// its download cache.
import { execFileSync } from "node:child_process";
import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

const require = createRequire(import.meta.url);
const dir = dirname(require.resolve("electron/package.json"));
const binary = join(dir, "dist", process.platform === "win32" ? "electron.exe" : "electron");

if (!existsSync(binary)) {
  console.log("[ensure-electron] downloading Electron runtime");
  execFileSync(process.execPath, [join(dir, "install.js")], { stdio: "inherit", cwd: dir });
}
