/**
 * The sidecar's stdout is reserved for newline-delimited JSON. Library or
 * Electron-adjacent code that uses the console's stdout levels is redirected
 * to stderr before any provider module is evaluated.
 */
const stderr = console.error.bind(console);
console.log = (...args: unknown[]) => stderr(...args);
console.info = (...args: unknown[]) => stderr(...args);
console.debug = (...args: unknown[]) => stderr(...args);
console.warn = (...args: unknown[]) => stderr(...args);
