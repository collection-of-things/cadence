import { useEffect, useState } from 'react';
import { usePrefs } from '../prefs';
import { hasEmbeddedWindowControls } from '../windowing';
import './window-controls.css';

const glyph = {
  stroke: 'currentColor',
  strokeWidth: 1.15,
  fill: 'none',
  strokeLinecap: 'round' as const,
  strokeLinejoin: 'round' as const,
};

function Glyph({ children }: { children: React.ReactNode }) {
  return (
    <svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
      {children}
    </svg>
  );
}

const MinimizeGlyph = () => (
  <Glyph><path d="M2 6h8" {...glyph} /></Glyph>
);
const MaximizeGlyph = () => (
  <Glyph><rect x="2" y="2" width="8" height="8" rx="1" {...glyph} /></Glyph>
);
const PlusGlyph = () => (
  <Glyph><path d="M6 2v8M2 6h8" {...glyph} /></Glyph>
);
const RestoreGlyph = () => (
  <Glyph>
    <path d="M4 4V2h6v6h-2" {...glyph} />
    <rect x="2" y="4" width="6" height="6" rx="1" {...glyph} />
  </Glyph>
);
const CloseGlyph = () => (
  <Glyph><path d="m2.5 2.5 7 7m0-7-7 7" {...glyph} /></Glyph>
);

type WindowAction = 'minimize' | 'maximize' | 'close';

export function windowControlOrder(style: 'windows' | 'macos'): WindowAction[] {
  return style === 'macos' ? ['close', 'minimize', 'maximize'] : ['minimize', 'maximize', 'close'];
}

/**
 * Windows/Linux window controls drawn in the renderer's own compositor. The
 * strip itself is click-through so the title-bar drag regions underneath keep
 * working; only the three buttons are interactive.
 */
export function WindowControls() {
  const api = typeof window === 'undefined' ? undefined : window.cadence;
  const style = usePrefs((p) => p.windowControlStyle);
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

  const activate = (action: WindowAction) => {
    if (action === 'minimize') api.app.minimize();
    else if (action === 'maximize') api.app.toggleMaximize();
    else api.app.close();
  };
  const glyphFor = (action: WindowAction) => {
    if (action === 'minimize') return <MinimizeGlyph />;
    if (action === 'maximize') {
      if (style === 'macos') return <PlusGlyph />;
      return maximized ? <RestoreGlyph /> : <MaximizeGlyph />;
    }
    return <CloseGlyph />;
  };
  const labelFor = (action: WindowAction) => {
    if (action === 'minimize') return 'Minimize window';
    if (action === 'maximize') return maximized ? 'Restore window' : 'Maximize window';
    return 'Close window';
  };
  const order = windowControlOrder(style);

  return (
    <div className={`window-controls is-${style}`} data-style={style}>
      {order.map((action) => (
        <button
          type="button"
          key={action}
          className={`is-${action}`}
          aria-label={labelFor(action)}
          title={labelFor(action).replace(' window', '')}
          onClick={() => activate(action)}
        >
          {glyphFor(action)}
        </button>
      ))}
    </div>
  );
}
