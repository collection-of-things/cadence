/**
 * True only inside Cadence's real Electron shell on platforms where the
 * renderer draws the window controls. Standalone browser previews keep their
 * browser chrome and never show a second set of controls.
 */
export function hasEmbeddedWindowControls(
  userAgent = typeof navigator === 'undefined' ? '' : navigator.userAgent,
  platform = typeof window === 'undefined' ? undefined : window.cadence?.app.platform,
): boolean {
  return userAgent.includes('CadenceShell') && platform !== undefined && platform !== 'darwin';
}
