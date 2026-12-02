import { afterEach, describe, expect, it, vi } from 'vitest';
import { renderToStaticMarkup } from 'react-dom/server';
import { WindowControls, windowControlOrder } from '../components/WindowControls';
import { hasEmbeddedWindowControls } from '../windowing';

function stubShell(platform: string) {
  vi.stubGlobal('navigator', { userAgent: 'Electron/45 CadenceShell' });
  vi.stubGlobal('window', {
    cadence: {
      app: {
        minimize() {},
        toggleMaximize() {},
        isMaximized: async () => false,
        onMaximizedChange: () => () => {},
        close() {},
        platform,
        versions: { electron: '45', chrome: '142', app: '0.1.0' },
      },
    },
  });
}

afterEach(() => vi.unstubAllGlobals());

describe('embedded window controls', () => {
  it('only enables renderer controls inside the non-macOS Electron shell', () => {
    expect(hasEmbeddedWindowControls('Electron CadenceShell', 'win32')).toBe(true);
    expect(hasEmbeddedWindowControls('Electron CadenceShell', 'linux')).toBe(true);
    expect(hasEmbeddedWindowControls('Electron CadenceShell', 'darwin')).toBe(false);
    expect(hasEmbeddedWindowControls('Mozilla/5.0 Chrome', undefined)).toBe(false);
  });

  it('renders minimize, maximize and close in Windows order', () => {
    stubShell('win32');
    const html = renderToStaticMarkup(<WindowControls />);
    expect(html).toContain('aria-label="Minimize window"');
    expect(html).toContain('aria-label="Maximize window"');
    expect(html).toContain('aria-label="Close window"');
    expect(html.indexOf('Minimize window')).toBeLessThan(html.indexOf('Maximize window'));
    expect(html.indexOf('Maximize window')).toBeLessThan(html.indexOf('Close window'));
  });

  it('uses traffic-light order for the macOS style', () => {
    expect(windowControlOrder('macos')).toEqual(['close', 'minimize', 'maximize']);
    expect(windowControlOrder('windows')).toEqual(['minimize', 'maximize', 'close']);
  });

  it('renders nothing in a standalone browser preview', () => {
    expect(renderToStaticMarkup(<WindowControls />)).toBe('');
  });
});
