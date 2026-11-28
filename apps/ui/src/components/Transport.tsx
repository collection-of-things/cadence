import { session } from '../session';
import { useUi } from '../hooks';
import { showsPauseControl } from '../store';
import { activeCapabilities } from '../routes';
import { NextIcon, PauseIcon, PlayIcon, PrevIcon, RepeatIcon, ShuffleIcon } from '../icons';
import './controls.css';

/**
 * Shuffle · previous · play/pause · next · repeat. Quiet glyph buttons
 * around one solid white play circle.
 */
export function Transport() {
  const status = useUi((s) => s.snapshot.status);
  const repeat = useUi((s) => s.queue.repeat);
  const shuffle = useUi((s) => s.queue.shuffle);
  const hasTrack = useUi((s) => s.snapshot.current !== null || s.queue.items.length > 0);
  const cap = useUi(activeCapabilities);
  const showPause = useUi((s) => showsPauseControl(s.snapshot));
  const busy = status === 'loading' || status === 'buffering';
  const canSkip = cap?.playback.canNextPrevious ?? true;
  const canPause = cap?.playback.canPause ?? true;

  return (
    <div className="transport">
      <button
        className={`ctl-btn ctl-side ${shuffle ? 'is-on' : ''}`}
        aria-label="Shuffle"
        aria-pressed={shuffle}
        title="Shuffle"
        onClick={() => session.toggleShuffle()}
      >
        <ShuffleIcon size={17} />
      </button>
      <button className="ctl-btn" aria-label="Previous track" title="Previous" disabled={!canSkip || !hasTrack} onClick={() => session.previous()}>
        <PrevIcon size={18} />
      </button>
      <button
        className={`ctl-btn ctl-play ${busy ? 'is-busy' : ''}`}
        aria-label={showPause ? 'Pause' : 'Play'}
        disabled={(showPause && !canPause) || !hasTrack}
        onClick={() => session.togglePlay({ fromButton: true })}
      >
        <span className={`icon-swap ${showPause ? '' : 'is-play'}`}>
          {showPause ? <PauseIcon size={18} /> : <PlayIcon size={18} />}
        </span>
      </button>
      <button className="ctl-btn" aria-label="Next track" title="Next" disabled={!canSkip || !hasTrack} onClick={() => session.next()}>
        <NextIcon size={18} />
      </button>
      <button
        className={`ctl-btn ctl-side ${repeat !== 'off' ? 'is-on' : ''}`}
        aria-label={`Repeat: ${repeat}`}
        aria-pressed={repeat !== 'off'}
        title={`Repeat: ${repeat}`}
        onClick={() => session.cycleRepeat()}
      >
        <RepeatIcon size={17} />
        {repeat === 'one' && <span className="ctl-one">1</span>}
      </button>
    </div>
  );
}
