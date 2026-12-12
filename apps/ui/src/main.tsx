import { StrictMode } from 'react';
import { createRoot } from 'react-dom/client';
import { App } from './App';
import { trackInputMode } from './inputMode';
import { session } from './session';
import { prefs } from './prefs';
import { hasEmbeddedWindowControls } from './windowing';
import { MockDataToggle } from './mock/MockDataToggle';
// Inter with its optical-size axis: display sizes get the tighter cut.
import '@fontsource-variable/inter/opsz.css';
// Figtree: the lyric display face in Now Playing.
import '@fontsource-variable/figtree';
import './styles.css';
import './motion.css';

// Screenshot/dev seam: lets capture scripts drive the mock session.
(window as unknown as { __cadenceSession?: typeof session }).__cadenceSession = session;

// Frameless window chrome differs per OS (traffic lights vs. embedded controls).
document.documentElement.dataset.platform = navigator.userAgent.includes('Mac') ? 'mac' : 'other';
document.documentElement.dataset.windowControls = hasEmbeddedWindowControls() ? 'embedded' : 'native';
document.documentElement.dataset.windowControlStyle = prefs.getState().windowControlStyle;

trackInputMode();

void session.init();

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
    {/* Dev-only dataset switch for stress-testing; never against the real bridge. */}
    {import.meta.env.DEV && !window.cadence && new URLSearchParams(location.search).has('mock_controls') && <MockDataToggle />}
  </StrictMode>,
);
