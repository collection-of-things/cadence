import { beforeEach, describe, expect, it, vi } from 'vitest';
import type {
  CoordinatorEvent,
  PlaybackCommand,
  PlaybackSnapshot,
  QueueItem,
  QueueState,
  TrackRef,
} from '@cadence/protocol';
import { createUiStore, displayOrder, nextQueueIndex, type StoreApiSurface, type UiSession } from '../store';

function track(id: string, route: TrackRef['route'] = 'local'): TrackRef {
  return {
    id,
    route,
    provider: 'local',
    title: `Track ${id}`,
    artists: [{ name: 'Test Artist' }],
    album: 'Test Album',
    durationMs: 200_000,
    source: { kind: 'file', path: `/music/${id}.flac` },
    availability: 'available',
  };
}

function qItem(id: string): QueueItem {
  return { queueId: `q-${id}`, track: track(id) };
}

function queue(items: QueueItem[], over: Partial<QueueState> = {}): QueueState {
  return { owner: 'coordinator', items, currentIndex: 0, shuffle: false, repeat: 'off', ...over };
}

function snap(over: Partial<PlaybackSnapshot> = {}): PlaybackSnapshot {
  return {
    status: 'playing',
    lease: { generationId: 1, route: 'local', queueId: 'q-a', issuedAtMs: 0 },
    current: qItem('a'),
    positionMs: 1000,
    positionAtMs: 1000,
    durationMs: 200_000,
    volume: 0.8,
    muted: false,
    ...over,
  };
}

interface FakeApi {
  api: StoreApiSurface;
  sent: PlaybackCommand[];
  emit(e: CoordinatorEvent): void;
}

function makeApi(initial: { snapshot?: PlaybackSnapshot; queue?: QueueState } = {}): FakeApi {
  const sent: PlaybackCommand[] = [];
  let cb: ((e: CoordinatorEvent) => void) | null = null;
  return {
    sent,
    emit: (e) => cb?.(e),
    api: {
      sendCommand: async (c) => {
        sent.push(c);
      },
      onEvent: (f) => {
        cb = f;
        return () => {
          cb = null;
        };
      },
      getSnapshot: async () => initial.snapshot ?? snap(),
      getQueue: async () => initial.queue ?? queue([qItem('a'), qItem('b'), qItem('c')]),
      getCapabilities: async () => [],
      library: { onScanProgress: () => () => {} },
    },
  };
}

let session: UiSession;
let fake: FakeApi;

beforeEach(async () => {
  fake = makeApi();
  session = createUiStore(fake.api);
  await session.init();
});

describe('init', () => {
  it('loads snapshot, queue and capabilities', () => {
    const s = session.store.getState();
    expect(s.ready).toBe(true);
    expect(s.snapshot.status).toBe('playing');
    expect(s.queue.items).toHaveLength(3);
    expect(s.generationId).toBe(1);
  });

  it('keeps authorization events received while the initial capability request is pending', async () => {
    const api = makeApi();
    const { MockCadenceApi } = await import('../mock/MockCadenceApi');
    const mock = new MockCadenceApi();
    const apple = (await mock.getCapabilities()).find(c => c.route === 'apple-musickit')!;
    mock.dispose();
    let release!: (value: typeof apple[]) => void;
    api.api.getCapabilities = () => new Promise(resolve => { release = resolve; });
    const loading = createUiStore(api.api);
    const pending = loading.init();
    api.emit({ kind: 'capabilities', route: 'apple-musickit', capabilities: { ...apple, state: 'ready' } });
    release([{ ...apple, state: 'unauthenticated' }]);
    await pending;
    expect(loading.store.getState().capabilities.find(c => c.route === 'apple-musickit')?.state).toBe('ready');
    loading.dispose();
  });
});

describe('event -> state mapping', () => {
  it('applies snapshot events and syncs the clock', () => {
    session.dispatch({ kind: 'snapshot', snapshot: snap({ status: 'paused', positionMs: 5000 }) });
    const s = session.store.getState();
    expect(s.snapshot.status).toBe('paused');
    expect(session.runtime.clock.playing).toBe(false);
    expect(session.runtime.clock.positionMs).toBe(5000);
  });

  it('applies position events to the runtime clock without notifying subscribers', () => {
    const listener = vi.fn();
    const unsub = session.store.subscribe(listener);
    session.dispatch({ kind: 'position', positionMs: 42_000, atMs: 2000, generationId: 1 });
    unsub();
    expect(listener).not.toHaveBeenCalled();
    expect(session.runtime.clock.positionMs).toBe(42_000);
    expect(session.runtime.clock.atMs).toBe(2000);
  });

  it('tells clock listeners about ticks, snapshots and seeks until they unsubscribe', () => {
    const listener = vi.fn();
    const off = session.runtime.onClock(listener);
    session.dispatch({ kind: 'position', positionMs: 42_000, atMs: 2000, generationId: 1 });
    expect(listener).toHaveBeenCalledTimes(1);
    session.dispatch({ kind: 'snapshot', snapshot: snap({ status: 'paused', positionMs: 5000 }) });
    expect(listener).toHaveBeenCalledTimes(2);
    session.seek(1000);
    expect(listener.mock.calls.length).toBeGreaterThanOrEqual(3);
    off();
    listener.mockClear();
    session.seek(2000);
    expect(listener).not.toHaveBeenCalled();
  });

  it('keeps the latest position tick when the snapshot is rebuilt by another event', () => {
    session.dispatch({ kind: 'position', positionMs: 42_000, atMs: 2000, generationId: 1 });
    session.dispatch({ kind: 'queue', queue: queue([qItem('a'), qItem('b')]) });
    expect(session.store.getState().snapshot.positionMs).toBe(42_000);
    expect(session.runtime.clock.positionMs).toBe(42_000);
  });

  it('tolerates fft events', () => {
    session.dispatch({ kind: 'fft', bands: [0.9], peak: 0.9, atMs: 7, generationId: 1 });
    expect(session.store.getState().snapshot.status).toBe('playing');
  });

  it('applies output events', () => {
    const output = { deviceName: 'DAC', sampleRateHz: 96_000, channels: 2, bitDepth: 24 as const, fidelityBypass: true, exclusive: true };
    session.dispatch({ kind: 'output', output });
    expect(session.store.getState().snapshot.output).toEqual(output);
  });

  it('replaces capability records per route', () => {
    const cap = {
      route: 'local' as const,
      state: 'ready' as const,
      playback: { engine: 'native-pcm' as const, canPlay: true, canPause: true, canSeek: true, canNextPrevious: true, gapless: 'yes' as const, exclusiveOutput: 'no' as const },
      audio: { pcmAccess: 'yes' as const, eq: 'yes' as const, replayGain: 'yes' as const },
      visuals: { kind: 'pcm-fft' as const },
      notes: [],
    };
    session.dispatch({ kind: 'capabilities', route: 'local', capabilities: cap });
    session.dispatch({ kind: 'capabilities', route: 'local', capabilities: { ...cap, state: 'degraded' } });
    const caps = session.store.getState().capabilities;
    expect(caps.filter((c) => c.route === 'local')).toHaveLength(1);
    expect(caps[0]!.state).toBe('degraded');
  });

  it('routes error events to toasts', () => {
    session.dispatch({ kind: 'error', route: 'apple-musickit', message: 'key refused', retriable: false });
    const toasts = session.store.getState().toasts;
    expect(toasts).toHaveLength(1);
    expect(toasts[0]!.route).toBe('apple-musickit');
    expect(toasts[0]!.message).toBe('key refused');
  });
});

describe('stale generation handling', () => {
  it('ignores position events from older generations', () => {
    session.dispatch({ kind: 'snapshot', snapshot: snap({ lease: { generationId: 5, route: 'local', queueId: 'q-a', issuedAtMs: 0 }, positionMs: 100 }) });
    session.dispatch({ kind: 'position', positionMs: 99_999, atMs: 1, generationId: 4 });
    expect(session.runtime.clock.positionMs).toBe(100);
    session.dispatch({ kind: 'position', positionMs: 77_777, atMs: 1, generationId: 5 });
    expect(session.runtime.clock.positionMs).toBe(77_777);
  });

  it('ignores stale trackEnded events', () => {
    session.dispatch({ kind: 'snapshot', snapshot: snap({ lease: { generationId: 5, route: 'local', queueId: 'q-a', issuedAtMs: 0 } }) });
    session.dispatch({ kind: 'trackEnded', queueId: 'q-a', generationId: 4 });
    expect(session.store.getState().snapshot.current?.queueId).toBe('q-a');
  });

  it('rejects snapshots carrying an older lease generation', () => {
    session.dispatch({ kind: 'snapshot', snapshot: snap({ lease: { generationId: 5, route: 'local', queueId: 'q-a', issuedAtMs: 0 }, status: 'paused' }) });
    session.dispatch({
      kind: 'snapshot',
      snapshot: snap({ lease: { generationId: 3, route: 'local', queueId: 'q-a', issuedAtMs: 0 }, status: 'playing', positionMs: 42 }),
    });
    expect(session.store.getState().snapshot.status).toBe('paused');
    // lease-less snapshots are always accepted (coordinator stopped state)
    session.dispatch({ kind: 'snapshot', snapshot: snap({ lease: null, status: 'stopped', current: null }) });
    expect(session.store.getState().snapshot.status).toBe('stopped');
  });
});

describe('trackEnded advance', () => {
  it('advances display to the next queue item', () => {
    session.dispatch({ kind: 'trackEnded', queueId: 'q-a', generationId: 1 });
    const s = session.store.getState();
    expect(s.snapshot.current?.queueId).toBe('q-b');
    expect(s.snapshot.status).toBe('loading');
    expect(s.snapshot.positionMs).toBe(0);
  });

  it('stops at the end of the queue when repeat is off', () => {
    session.dispatch({ kind: 'queue', queue: queue([qItem('a'), qItem('b')], { currentIndex: 1 }) });
    session.dispatch({ kind: 'trackEnded', queueId: 'q-b', generationId: 1 });
    expect(session.store.getState().snapshot.status).toBe('stopped');
  });

  it('repeats the track when repeat is one', () => {
    session.dispatch({ kind: 'queue', queue: queue([qItem('a'), qItem('b')], { repeat: 'one' }) });
    session.dispatch({ kind: 'trackEnded', queueId: 'q-a', generationId: 1 });
    expect(session.store.getState().snapshot.current?.queueId).toBe('q-a');
  });

  it('follows shuffle order', () => {
    session.dispatch({
      kind: 'queue',
      queue: queue([qItem('a'), qItem('b'), qItem('c')], { shuffle: true, shuffleOrder: [0, 2, 1], currentIndex: 0 }),
    });
    session.dispatch({ kind: 'trackEnded', queueId: 'q-a', generationId: 1 });
    expect(session.store.getState().snapshot.current?.queueId).toBe('q-c');
  });
});

describe('commands', () => {
  it('sends queue operations', () => {
    session.removeQueueItems(['q-a', 'q-b']);
    session.moveQueueItem(0, 2);
    session.insertNext(track('x'));
    session.playTracks([track('y'), track('z')], 1);
    expect(fake.sent[0]).toEqual({ kind: 'remove', queueIds: ['q-a', 'q-b'] });
    expect(fake.sent[1]).toEqual({ kind: 'move', fromIndex: 0, toIndex: 2 });
    expect(fake.sent[2]!.kind).toBe('insertNext');
    const setQ = fake.sent[3];
    expect(setQ!.kind).toBe('setQueue');
    if (setQ!.kind === 'setQueue') {
      expect(setQ!.items).toHaveLength(2);
      expect(setQ!.startIndex).toBe(1);
      expect(setQ!.autoplay).toBe(true);
    }
  });

  it('seek clamps to duration and updates optimistically', () => {
    session.seek(999_999);
    expect(fake.sent.at(-1)).toEqual({ kind: 'seek', positionMs: 200_000 });
    expect(session.runtime.clock.positionMs).toBe(200_000);
  });

  it('keeps the latest seek visible while earlier playback updates arrive', async () => {
    let finish!: () => void;
    fake.api.sendCommand = (command) => {
      fake.sent.push(command);
      return new Promise<void>((resolve) => { finish = resolve; });
    };
    session.seek(10_000);
    session.dispatch({ kind: 'position', generationId: 1, positionMs: 1_500, atMs: Date.now() });
    expect(session.runtime.clock.positionMs).toBe(10_000);
    session.seek(15_000);
    session.seek(20_000);
    expect(fake.sent).toEqual([{ kind: 'seek', positionMs: 10_000 }]);
    session.dispatch({ kind: 'snapshot', snapshot: snap({ positionMs: 10_000, positionAtMs: Date.now() }) });
    expect(session.runtime.clock.positionMs).toBe(20_000);
    finish();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(fake.sent).toEqual([{ kind: 'seek', positionMs: 10_000 }, { kind: 'seek', positionMs: 20_000 }]);
    finish();
    await new Promise((resolve) => setTimeout(resolve, 0));
    session.dispatch({ kind: 'position', generationId: 1, positionMs: 20_100, atMs: Date.now() });
    expect(session.runtime.clock.positionMs).toBe(20_100);
  });

  it('does not send a queued seek after navigation', async () => {
    let finish!: () => void;
    fake.api.sendCommand = (command) => {
      fake.sent.push(command);
      return command.kind === 'seek' ? new Promise<void>((resolve) => { finish = resolve; }) : Promise.resolve();
    };
    session.seek(10_000);
    session.seek(20_000);
    session.previous();
    finish();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(fake.sent).toEqual([{ kind: 'seek', positionMs: 10_000 }, { kind: 'previous' }]);
  });

  it('togglePlay maps status to the right command', () => {
    session.togglePlay();
    expect(fake.sent.at(-1)).toEqual({ kind: 'pause' });
    session.dispatch({ kind: 'snapshot', snapshot: snap({ status: 'paused' }) });
    session.togglePlay();
    expect(fake.sent.at(-1)).toEqual({ kind: 'resume' });
  });

  it('togglePlay on a restored session (paused, no lease) sends resume', () => {
    // Restored playback comes back paused without a lease; the transport
    // must resume the coordinator's remembered item, not replay queue[0].
    session.dispatch({ kind: 'snapshot', snapshot: snap({ status: 'paused', lease: null, positionMs: 42_000 }) });
    session.togglePlay();
    expect(fake.sent.at(-1)).toEqual({ kind: 'resume' });
  });

  it('togglePlay on an idle restored queue (stopped, items, nothing selected) sends play', () => {
    // "Play next" additions on an empty queue persist currentIndex -1; after
    // relaunch the queue is populated but nothing is current. The transport
    // must still issue a bare play — the coordinator starts the first item.
    session.dispatch({ kind: 'snapshot', snapshot: snap({ status: 'stopped', lease: null, current: null }) });
    session.dispatch({ kind: 'queue', queue: queue([qItem('a'), qItem('b')], { currentIndex: -1 }) });
    session.togglePlay();
    expect(fake.sent.at(-1)).toEqual({ kind: 'play' });
  });

  it('togglePlay on a paused provider session sends resume', () => {
    session.dispatch({
      kind: 'snapshot',
      snapshot: snap({ status: 'paused', lease: { generationId: 1, route: 'apple-musickit', queueId: 'q-a', issuedAtMs: 0 } }),
    });
    session.togglePlay();
    expect(fake.sent.at(-1)).toEqual({ kind: 'resume' });
  });

  it('pauses buffering YouTube Music with the song clock held', () => {
    session.dispatch({
      kind: 'snapshot',
      snapshot: snap({
        status: 'buffering',
        lease: { generationId: 1, route: 'youtube-music', queueId: 'q-a', issuedAtMs: 0 },
      }),
    });

    expect(session.runtime.clock.playing).toBe(false);
    session.togglePlay();
    expect(fake.sent.at(-1)).toEqual({ kind: 'pause' });
  });

  it('insertNext forwards a provider track with its provider source intact', () => {
    const appleTrack: TrackRef = {
      ...track('am-1'),
      route: 'apple-musickit',
      provider: 'apple',
      title: 'Play It Again',
      source: { kind: 'provider', providerItemId: 'am-1' },
    };
    session.insertNext(appleTrack);
    const cmd = fake.sent.at(-1);
    expect(cmd?.kind).toBe('insertNext');
    if (cmd?.kind === 'insertNext') {
      expect(cmd.items[0]!.track.route).toBe('apple-musickit');
      expect(cmd.items[0]!.track.source).toEqual({ kind: 'provider', providerItemId: 'am-1' });
    }
  });

  it('cycleRepeat rotates off -> all -> one', () => {
    session.cycleRepeat();
    expect(fake.sent.at(-1)).toEqual({ kind: 'setRepeat', repeat: 'all' });
    session.dispatch({ kind: 'queue', queue: queue([qItem('a')], { repeat: 'all' }) });
    session.cycleRepeat();
    expect(fake.sent.at(-1)).toEqual({ kind: 'setRepeat', repeat: 'one' });
  });

  it('setFidelityMode sends the fidelity command', () => {
    session.setFidelityMode(true);
    expect(fake.sent.at(-1)).toEqual({ kind: 'setFidelityMode', enabled: true });
    session.setFidelityMode(false);
    expect(fake.sent.at(-1)).toEqual({ kind: 'setFidelityMode', enabled: false });
  });

  it('setEq forwards the band shape to api.audio; devices round-trip', async () => {
    const calls: { freqHz: number; gainDb: number }[][] = [];
    const devices = [{ name: 'DAC', isDefault: true }];
    const picked: (string | null)[] = [];
    fake.api.audio = {
      setEq: async (b) => {
        calls.push(b);
      },
      listDevices: async () => devices,
      setDevice: async (n) => {
        picked.push(n);
      },
    };
    const bands = [
      { freqHz: 60, gainDb: 3 },
      { freqHz: 2400, gainDb: -1.5 },
      { freqHz: 15000, gainDb: 0 },
    ];
    session.setEq(bands);
    await new Promise((r) => setTimeout(r, 0));
    expect(calls).toEqual([bands]);
    session.setEq([]); // Flat
    await new Promise((r) => setTimeout(r, 0));
    expect(calls[1]).toEqual([]);
    expect(await session.listDevices()).toEqual(devices);
    session.setDevice('DAC');
    session.setDevice(null);
    await new Promise((r) => setTimeout(r, 0));
    expect(picked).toEqual(['DAC', null]);
  });

  it('toasts on command rejection', async () => {
    fake.api.sendCommand = async () => {
      throw new Error('boom');
    };
    session.next();
    await new Promise((r) => setTimeout(r, 0));
    expect(session.store.getState().toasts[0]?.message).toBe('boom');
  });
});

describe('queue order helpers', () => {
  it('computes nextQueueIndex across modes', () => {
    const base = queue([qItem('a'), qItem('b')]);
    expect(nextQueueIndex(base)).toBe(1);
    expect(nextQueueIndex(queue(base.items, { currentIndex: 1 }))).toBe(-1);
    expect(nextQueueIndex(queue(base.items, { currentIndex: 1, repeat: 'all' }))).toBe(0);
    expect(nextQueueIndex(queue(base.items, { currentIndex: 0, repeat: 'one' }))).toBe(0);
    expect(nextQueueIndex(queue(base.items, { shuffle: true, shuffleOrder: [1, 0], currentIndex: 1 }))).toBe(0);
  });

  it('displayOrder falls back to base order', () => {
    const items = [qItem('a'), qItem('b'), qItem('c')];
    expect(displayOrder(queue(items))).toEqual([0, 1, 2]);
    expect(displayOrder(queue(items, { shuffle: true, shuffleOrder: [2, 0, 1] }))).toEqual([2, 0, 1]);
  });
});

describe('phone owns playback', () => {
  it('shows the phone in the player, sends transport to it, and returns on playHere', async () => {
    const { MockCadenceApi } = await import('../mock/MockCadenceApi');
    const mock = new MockCadenceApi();
    const s = createUiStore(mock);
    await s.init();
    await mock.remote.setEnabled(true);
    await new Promise((r) => setTimeout(r, 0));
    const before = s.store.getState();
    expect(before.remote?.server.kind).toBe('on');
    const current = before.localSnapshot.current;
    expect(current).not.toBeNull();

    s.playOnDevice('mock-phone');
    await new Promise((r) => setTimeout(r, 10));
    let st = s.store.getState();
    expect(st.remote?.activeOutput?.deviceName).toBe('Pixel 9');
    expect(st.snapshot.status).toBe('playing');
    expect(st.snapshot.current?.queueId).toBe(current?.queueId);
    expect(st.localSnapshot.status).toBe('paused');

    // Pause from the player bar goes to the phone; the computer stays paused.
    s.togglePlay();
    await new Promise((r) => setTimeout(r, 10));
    st = s.store.getState();
    expect(st.remote?.activeOutput?.playing).toBe(false);
    expect(st.snapshot.status).toBe('paused');
    expect(st.localSnapshot.status).toBe('paused');

    s.playHere();
    await new Promise((r) => setTimeout(r, 10));
    st = s.store.getState();
    expect(st.remote?.activeOutput).toBeNull();
    expect(st.snapshot).toBe(st.localSnapshot);
    s.dispose();
    mock.dispose();
  });

  it('refuses to hand off to a phone that is not connected', async () => {
    const { MockCadenceApi } = await import('../mock/MockCadenceApi');
    const mock = new MockCadenceApi();
    const s = createUiStore(mock);
    await s.init();
    await mock.remote.setEnabled(true);
    s.playOnDevice('mock-ipad');
    await new Promise((r) => setTimeout(r, 10));
    const st = s.store.getState();
    expect(st.remote?.activeOutput ?? null).toBeNull();
    expect(st.toasts.at(-1)?.message).toMatch(/not connected/);
    s.dispose();
    mock.dispose();
  });
});

describe('routes that need sign-in to play', () => {
  async function signedOutApple() {
    const { MockCadenceApi } = await import('../mock/MockCadenceApi');
    const mock = new MockCadenceApi();
    const apple = (await mock.getCapabilities()).find((c) => c.route === 'apple-musickit')!;
    mock.dispose();
    const capability = { ...apple, state: 'unauthenticated' as const, playback: { ...apple.playback, canPlay: false } };
    const appleItem: QueueItem = { queueId: 'q-am', track: track('am', 'apple-musickit') };
    const api = makeApi({
      snapshot: snap({ status: 'stopped', lease: null, current: null }),
      queue: queue([appleItem], { currentIndex: -1 }),
    });
    const signIns: string[] = [];
    api.api.getCapabilities = async () => [capability];
    api.api.routes = {
      signIn: async (route) => {
        signIns.push(route);
      },
      signOut: async () => {},
    } as NonNullable<StoreApiSurface['routes']>;
    const s = createUiStore(api.api);
    await s.init();
    return { s, api, signIns, capability, appleItem };
  }

  it('an explicit Play opens sign-in and sends no command', async () => {
    const { s, api, signIns } = await signedOutApple();
    s.playTracks([track('x', 'apple-musickit'), track('y', 'apple-musickit')], 0);
    await Promise.resolve();
    expect(api.sent).toEqual([]);
    expect(signIns).toEqual(['apple-musickit']);
    s.dispose();
  });

  it('playing a queued item opens sign-in and sends no command', async () => {
    const { s, api, signIns, appleItem } = await signedOutApple();
    s.playQueueId(appleItem.queueId);
    await Promise.resolve();
    expect(api.sent).toEqual([]);
    expect(signIns).toEqual(['apple-musickit']);
    s.dispose();
  });

  it('the transport Play button opens sign-in and sends nothing', async () => {
    const { s, api, signIns } = await signedOutApple();
    s.togglePlay({ fromButton: true });
    expect(api.sent).toEqual([]);
    expect(signIns).toEqual(['apple-musickit']);
    expect(s.store.getState().toasts).toEqual([]);
    s.dispose();
  });

  it('space and media keys explain with one Sign in toast instead of failing', async () => {
    const { s, api, signIns } = await signedOutApple();
    s.togglePlay();
    s.togglePlay();
    expect(api.sent).toEqual([]);
    expect(signIns).toEqual([]);
    const toasts = s.store.getState().toasts;
    expect(toasts).toHaveLength(1);
    expect(toasts[0]).toMatchObject({ route: 'apple-musickit', code: 'unauthenticated', retriable: false });
    s.dispose();
  });

  it('plays normally once the route reports it can play', async () => {
    const { s, api, signIns, capability } = await signedOutApple();
    api.emit({ kind: 'capabilities', route: 'apple-musickit', capabilities: { ...capability, state: 'ready', playback: { ...capability.playback, canPlay: true } } });
    s.playTracks([track('x', 'apple-musickit')], 0);
    expect(api.sent.map((c) => c.kind)).toEqual(['setQueue']);
    expect(signIns).toEqual([]);
    s.dispose();
  });

  it('a route that plays signed out (YouTube Music) is never gated', async () => {
    const { s, api } = await signedOutApple();
    s.playTracks([track('yt', 'youtube-music')], 0);
    expect(api.sent.map((c) => c.kind)).toEqual(['setQueue']);
    s.dispose();
  });
});

describe('error toasts', () => {
  it('carry the route error code', () => {
    session.dispatch({ kind: 'error', route: 'apple-musickit', message: 'Sign in to Apple Music to play full songs.', retriable: false, code: 'unauthenticated' });
    expect(session.store.getState().toasts.at(-1)).toMatchObject({ code: 'unauthenticated', retriable: false });
  });

  it('collapse a repeated cause into one toast', () => {
    const e = { kind: 'error', route: 'apple-musickit', message: 'Sign in to Apple Music to play full songs.', retriable: false, code: 'unauthenticated' } as const;
    session.dispatch(e);
    session.dispatch({ ...e, message: 'Apple Music is signed out — sign in to use it.' });
    session.dispatch({ kind: 'error', route: 'local', message: 'play failed: x', retriable: true });
    session.dispatch({ kind: 'error', route: 'local', message: 'play failed: x', retriable: true });
    const toasts = session.store.getState().toasts;
    expect(toasts.map((t) => t.route)).toEqual(['apple-musickit', 'local']);
    expect(toasts[0]!.message).toBe('Apple Music is signed out — sign in to use it.');
  });

  it('keep distinct failures apart', () => {
    session.dispatch({ kind: 'error', route: 'local', message: 'play failed: a', retriable: true });
    session.dispatch({ kind: 'error', route: 'local', message: 'play failed: b', retriable: true });
    expect(session.store.getState().toasts).toHaveLength(2);
  });
});
