import { useEffect, useState } from 'react';
import { hasEmbeddedWindowControls } from '../windowing';
import './window-controls.css';

const glyph = {
  stroke: 'currentColor',
  strokeWidth: 1,
  fill: 'none',
} as const;

function Glyph({ children }: { children: React.ReactNode }) {
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
      {children}
    </svg>
  );
}

const MinimizeGlyph = () => (
  <Glyph><path d="M1.5 6h9" {...glyph} /></Glyph>
);
const MaximizeGlyph = () => (
  <Glyph><rect x="1.5" y="1.5" width="9" height="9" {...glyph} /></Glyph>
);
const RestoreGlyph = () => (
  <Glyph>
    <path d="M3.5 3.5v-2h7v7h-2" {...glyph} />
    <rect x="1.5" y="3.5" width="7" height="7" {...glyph} />
  </Glyph>
);
const CloseGlyph = () => (
  <Glyph><path d="m1.5 1.5 9 9m0-9-9 9" {...glyph} /></Glyph>
);

/**
 * Windows/Linux window controls drawn in the renderer's own compositor. The
 * strip itself is click-through so the title-bar drag regions underneath keep
 * working; only the three buttons are interactive.
 */
export function WindowControls() {
  const api = typeof window === 'undefined' ? undefined : window.cadence;
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!api) return;
    let live = true;
    void api.app.isMaximized()
      .then((next) => { if (live) setMaximized(next); })
      .catch(() => undefined);
    const unsubscribe = api.app.onMaximizedChange(setMaximized);
    return () => {
      live = false;
      unsubscribe();
    };
  }, [api]);

  if (!api || !hasEmbeddedWindowControls()) return null;

  return (
    <div className="window-controls">
      <button type="button" aria-label="Minimize window" title="Minimize" onClick={() => api.app.minimize()}>
        <MinimizeGlyph />
      </button>
      <button
        type="button"
        aria-label={maximized ? 'Restore window' : 'Maximize window'}
        title={maximized ? 'Restore' : 'Maximize'}
        onClick={() => api.app.toggleMaximize()}
      >
        {maximized ? <RestoreGlyph /> : <MaximizeGlyph />}
      </button>
      <button type="button" className="is-close" aria-label="Close window" title="Close" onClick={() => api.app.close()}>
        <CloseGlyph />
      </button>
    </div>
  );
}
