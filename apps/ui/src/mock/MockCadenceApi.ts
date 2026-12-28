import type {
  ActiveOutput,
  CadenceApi,
  CatalogContainer,
  CatalogEntry,
  CatalogPage,
  CatalogRequest,
  CoordinatorEvent,
  LyricsRequest,
  LyricsResult,
  LibraryAlbum,
  LibraryQuery,
  PlatformId,
  PlaybackCommand,
  PlaybackSnapshot,
  QueueState,
  RemoteStatus,
  RouteCapabilities,
  RouteId,
  ScanProgress,
  TrackRef,
} from '@cadence/protocol';
import { makeCapabilities, makeDemoLibrary, makeLibrary, svgArtwork } from './data';
import { mockAppleSearch } from './appleSearch';

function clone<T>(v: T): T {
  return JSON.parse(JSON.stringify(v)) as T;
}

/**
 * Simulates the whole coordinator session for standalone `vite dev`:
 * queue truth, position clock, capability records for
 * every route (including unauthenticated providers), library + scan.
 */
export class MockCadenceApi implements CadenceApi {
  private snapshot: PlaybackSnapshot;
  private queue: QueueState;
  private caps: RouteCapabilities[];
  private tracks: TrackRef[];
  private albums: LibraryAlbum[];
  /** Apple-side catalog truth. In demo mode it is its own library; otherwise
   *  it is the apple-route slice of the mock library, as before. */
  private catalogTracks: TrackRef[];
  private catalogAlbums: LibraryAlbum[];
  private listeners = new Set<(e: CoordinatorEvent) => void>();
  private scanListeners = new Set<(p: ScanProgress) => void>();
  private spectrumListeners = new Set<(frame: Extract<CoordinatorEvent, { kind: 'fft' }>) => void>();
  private timer: ReturnType<typeof setInterval> | null = null;
  private generation = 1;
  /** `?cadence_mock=` value: worst, empty, offline, one, many. */
  private mockMode: string | null = null;
  private activePlatform: PlatformId = 'local';
  private pendingTimers = new Set<ReturnType<typeof setTimeout>>();
  /** Last EQ band set applied via audio.setEq (inspectable in tests). */
  eqBands: { freqHz: number; gainDb: number }[] = [];
  private devices = [
    { name: 'Default Output (PipeWire)', isDefault: true },
    { name: 'SMSL M500 USB DAC', isDefault: false },
    { name: 'HDMI Audio Output', isDefault: false },
  ];

  constructor() {
    const mockMode = typeof location !== 'undefined' ? new URLSearchParams(location.search).get('cadence_mock') : null;
    this.mockMode = mockMode;
    // `?cadence_platform=apple` opens on Apple Music, so the catalog and its search show at once.
    const platform = typeof location !== 'undefined' ? new URLSearchParams(location.search).get('cadence_platform') : null;
    if (platform === 'apple') this.activePlatform = 'apple';
    const worstCase = mockMode === 'worst';
    const demoMode = mockMode === 'demo';
    const { tracks, albums } = makeLibrary(worstCase);
    if (demoMode) {
      const demoLib = makeDemoLibrary();
      this.tracks = demoLib.local.tracks;
      this.albums = demoLib.local.albums;
      this.catalogTracks = demoLib.apple.tracks;
      this.catalogAlbums = demoLib.apple.albums;
    } else {
      this.tracks = tracks;
      this.albums = albums;
      this.catalogTracks = tracks.filter((t) => t.route === 'apple-musickit');
      this.catalogAlbums = albums.filter((a) => this.catalogTracks.some((t) => t.album === a.title));
    }
    this.caps = makeCapabilities();
    if (demoMode) {
      // The demo pretends Apple Music is signed in and playing.
      const apple = this.routeCaps('apple-musickit');
      if (apple) {
        apple.state = 'ready';
        delete apple.stateDetail;
        apple.playback.canPlay = apple.playback.canPause = apple.playback.canSeek = apple.playback.canNextPrevious = true;
      }
    }

    const demo = [tracks[0]!, tracks[8]!, tracks[9]!, tracks[17]!, tracks[24]!, tracks[31]!, tracks[32]!, tracks[5]!];
    const worst = [tracks[0]!, tracks[1]!, tracks[2]!, tracks[3]!, tracks[4]!, tracks[5]!, tracks[6]!, tracks[8]!];
    const initial =
      mockMode === 'empty' ? [] :
      mockMode === 'one' ? [tracks[0]!] :
      mockMode === 'many' ? Array.from({ length: 1000 }, (_, i) => tracks[i % tracks.length]!) :
      demoMode ? this.demoQueue() :
      worstCase ? worst : demo;
    this.queue = {
      owner: 'coordinator',
      items: initial.map((track, i) => ({
        queueId: `q-${i}-${track.id}`,
        track,
        origin: { kind: 'manual' as const },
      })),
      currentIndex: initial.length > 0 ? 0 : -1,
      shuffle: false,
      repeat: 'off',
    };
    const current = this.queue.items[0] ?? null;
    this.snapshot = {
      status: current ? 'paused' : 'stopped',
      lease: current ? { generationId: this.generation, route: current.track.route, queueId: current.queueId, issuedAtMs: Date.now() } : null,
      current,
      positionMs: current ? 47_000 : 0,
      positionAtMs: Date.now(),
      durationMs: current?.track.durationMs ?? 0,
      volume: 0.8,
      muted: false,
      output: {
        deviceName: 'Default Output (PipeWire)',
        sampleRateHz: 44_100,
        channels: 2,
        bitDepth: 16,
        fidelityBypass: false,
        exclusive: false,
      },
    };
    this.timer = setInterval(() => this.tick(), 50);
  }

  /** Queue for the landing-page demo: local albums and Apple songs in one
   *  Up Next, paused part-way through the first track. */
  private demoQueue(): TrackRef[] {
    const find = (list: TrackRef[], title: string): TrackRef => {
      const track = list.find((t) => t.title === title);
      if (!track) throw new Error(`demo queue is missing "${title}"`);
      return track;
    };
    return [
      find(this.tracks, 'Dreams'),
      find(this.catalogTracks, 'Blinding Lights'),
      find(this.tracks, 'Weird Fishes/Arpeggi'),
      find(this.catalogTracks, 'Birds of a Feather'),
      find(this.tracks, 'The Less I Know the Better'),
      find(this.tracks, 'Get Lucky'),
    ];
  }

  dispose() {
    if (this.timer) clearInterval(this.timer);
    for (const t of this.pendingTimers) clearTimeout(t);
  }

  private later(fn: () => void, ms: number) {
    const t = setTimeout(() => {
      this.pendingTimers.delete(t);
      fn();
    }, ms);
    this.pendingTimers.add(t);
  }

  private emit(e: CoordinatorEvent) {
    for (const cb of this.listeners) cb(e);
  }

  private emitSnapshot() {
    this.emit({ kind: 'snapshot', snapshot: clone(this.snapshot) });
  }

  private routeCaps(route: RouteId): RouteCapabilities | undefined {
    return this.caps.find((c) => c.route === route);
  }

  private tick() {
    const s = this.snapshot;
    if (s.status !== 'playing' || !s.lease) return;
    s.positionMs += 50;
    if (Math.floor(s.positionMs / 500) !== Math.floor((s.positionMs - 50) / 500)) {
      s.positionAtMs = Date.now();
      this.emit({ kind: 'position', positionMs: s.positionMs, atMs: s.positionAtMs, generationId: s.lease.generationId });
    }
    if (s.positionMs >= s.durationMs && s.current) {
      const queueId = s.current.queueId;
      const gen = s.lease.generationId;
      this.emit({ kind: 'trackEnded', queueId, generationId: gen });
      this.advance();
    }
  }

  private advance() {
    const q = this.queue;
    const next = this.nextIndex();
    if (next === -1) {
      this.snapshot.status = 'stopped';
      this.snapshot.positionMs = 0;
      this.emitSnapshot();
      return;
    }
    q.currentIndex = next;
    this.emit({ kind: 'queue', queue: clone(q) });
    this.loadCurrent(true);
  }

  private nextIndex(): number {
    const q = this.queue;
    const i = q.currentIndex;
    if (q.repeat === 'one') return i;
    if (q.shuffle && q.shuffleOrder && q.shuffleOrder.length === q.items.length) {
      const pos = q.shuffleOrder.indexOf(i);
      const np = pos + 1;
      if (np >= q.shuffleOrder.length) return q.repeat === 'all' ? q.shuffleOrder[0]! : -1;
      return q.shuffleOrder[np]!;
    }
    const n = i + 1;
    if (n >= q.items.length) return q.repeat === 'all' && q.items.length ? 0 : -1;
    return n;
  }

  private loadCurrent(autoplay: boolean) {
    const item = this.queue.items[this.queue.currentIndex];
    if (!item) return;
    const caps = this.routeCaps(item.track.route);
    this.generation += 1;
    this.snapshot = {
      ...this.snapshot,
      status: caps && caps.state !== 'ready' && !caps.playback.canPlay ? 'error' : 'loading',
      lease: { generationId: this.generation, route: item.track.route, queueId: item.queueId, issuedAtMs: Date.now() },
      current: clone(item),
      positionMs: 0,
      positionAtMs: Date.now(),
      durationMs: item.track.durationMs,
    };
    if (this.snapshot.status === 'error') {
      this.snapshot.lastError = {
        route: item.track.route,
        queueId: item.queueId,
        message: caps?.stateDetail ?? 'Route is not ready.',
        retriable: false,
      };
      this.emitSnapshot();
      this.emit({ kind: 'error', route: item.track.route, queueId: item.queueId, message: this.snapshot.lastError.message, retriable: false });
      return;
    }
    this.emitSnapshot();
    this.later(() => {
      if (this.snapshot.lease?.generationId !== this.generation) return;
      this.snapshot.status = autoplay ? 'playing' : 'paused';
      this.snapshot.positionAtMs = Date.now();
      this.emitSnapshot();
      const out = this.outputFor(item.track.route);
      this.emit({ kind: 'output', output: out });
    }, 160 + Math.random() * 140);
  }

  private outputFor(route: RouteId): ActiveOutput {
    const base = this.snapshot.output ?? {
      deviceName: 'Default Output (PipeWire)',
      sampleRateHz: 44_100,
      channels: 2,
      bitDepth: 16 as const,
      fidelityBypass: false,
      exclusive: false,
    };
    if (route === 'local') return { ...base, sampleRateHz: 48_000, bitDepth: 'float' };
    if (route === 'spotify-librespot') return { ...base, sampleRateHz: 44_100, bitDepth: 'float' };
    return base;
  }

  async sendCommand(cmd: PlaybackCommand): Promise<void> {
    await Promise.resolve();
    if (this.routeToMockPhone(cmd)) return;
    const q = this.queue;
    const s = this.snapshot;
    switch (cmd.kind) {
      case 'setQueue': {
        q.items = clone(cmd.items);
        q.currentIndex = Math.max(0, Math.min(cmd.startIndex ?? 0, q.items.length - 1));
        delete q.shuffleOrder;
        this.emit({ kind: 'queue', queue: clone(q) });
        this.loadCurrent(cmd.autoplay !== false);
        break;
      }
      case 'insertNext': {
        const at = q.currentIndex >= 0 ? q.currentIndex + 1 : 0;
        q.items.splice(at, 0, ...clone(cmd.items));
        this.fixShuffle();
        this.emit({ kind: 'queue', queue: clone(q) });
        break;
      }
      case 'append': {
        q.items.push(...clone(cmd.items));
        this.fixShuffle();
        this.emit({ kind: 'queue', queue: clone(q) });
        break;
      }
      case 'remove': {
        const curId = q.items[q.currentIndex]?.queueId;
        q.items = q.items.filter((it) => !cmd.queueIds.includes(it.queueId));
        q.currentIndex = curId ? q.items.findIndex((it) => it.queueId === curId) : -1;
        this.fixShuffle();
        this.emit({ kind: 'queue', queue: clone(q) });
        break;
      }
      case 'move': {
        const [it] = q.items.splice(cmd.fromIndex, 1);
        if (it) q.items.splice(cmd.toIndex, 0, it);
        const curId = s.current?.queueId;
        if (curId) q.currentIndex = q.items.findIndex((x) => x.queueId === curId);
        this.fixShuffle();
        this.emit({ kind: 'queue', queue: clone(q) });
        break;
      }
      case 'play': {
        if (cmd.queueId) {
          const idx = q.items.findIndex((it) => it.queueId === cmd.queueId);
          if (idx >= 0) {
            q.currentIndex = idx;
            this.emit({ kind: 'queue', queue: clone(q) });
            this.loadCurrent(true);
          }
        } else this.loadCurrent(true);
        break;
      }
      case 'pause':
        if (s.status === 'playing') {
          s.status = 'paused';
          s.positionAtMs = Date.now();
          this.emitSnapshot();
        }
        break;
      case 'resume':
        if (s.status === 'paused') {
          s.status = 'playing';
          s.positionAtMs = Date.now();
          this.emitSnapshot();
        }
        break;
      case 'stop':
        s.status = 'stopped';
        s.positionMs = 0;
        this.emitSnapshot();
        break;
      case 'next':
        this.advance();
        break;
      case 'previous': {
        if (s.positionMs > 3000) {
          s.positionMs = 0;
          s.positionAtMs = Date.now();
          this.emitSnapshot();
          break;
        }
        const prev = q.currentIndex - 1;
        if (prev >= 0) {
          q.currentIndex = prev;
          this.emit({ kind: 'queue', queue: clone(q) });
          this.loadCurrent(true);
        }
        break;
      }
      case 'seek':
        s.positionMs = Math.max(0, Math.min(cmd.positionMs, s.durationMs));
        s.positionAtMs = Date.now();
        if (s.lease) this.emit({ kind: 'position', positionMs: s.positionMs, atMs: s.positionAtMs, generationId: s.lease.generationId });
        break;
      case 'setVolume':
        s.volume = Math.max(0, Math.min(1, cmd.volume));
        this.emitSnapshot();
        break;
      case 'setMuted':
        s.muted = cmd.muted;
        this.emitSnapshot();
        break;
      case 'setRepeat':
        q.repeat = cmd.repeat;
        this.emit({ kind: 'queue', queue: clone(q) });
        break;
      case 'setShuffle': {
        q.shuffle = cmd.shuffle;
        if (q.shuffle) {
          const order = q.items.map((_, i) => i).filter((i) => i !== q.currentIndex);
          for (let i = order.length - 1; i > 0; i--) {
            const j = Math.floor(Math.random() * (i + 1));
            [order[i], order[j]] = [order[j]!, order[i]!];
          }
          q.shuffleOrder = q.currentIndex >= 0 ? [q.currentIndex, ...order] : order;
        } else {
          delete q.shuffleOrder;
        }
        this.emit({ kind: 'queue', queue: clone(q) });
        break;
      }
      case 'switchRoute': {
        const item = q.items.find((it) => it.queueId === cmd.queueId);
        if (item && this.snapshot.lease) {
          this.snapshot.lease = { ...this.snapshot.lease, route: cmd.route };
          this.emitSnapshot();
        }
        break;
      }
      case 'setFidelityMode': {
        if (s.output) {
          s.output = { ...s.output, fidelityBypass: cmd.enabled };
          this.emit({ kind: 'output', output: clone(s.output) });
        }
        break;
      }
      case 'setReplayGain': {
        s.replayGain = cmd.enabled;
        this.emitSnapshot();
        break;
      }
    }
  }

  private fixShuffle() {
    const q = this.queue;
    if (!q.shuffleOrder) return;
    q.shuffleOrder = q.shuffleOrder.filter((i) => i < q.items.length);
  }

  async getSnapshot() {
    return clone(this.snapshot);
  }
  async getQueue() {
    return clone(this.queue);
  }
  async getCapabilities() {
    return clone(this.caps);
  }

  onEvent(cb: (e: CoordinatorEvent) => void) {
    this.listeners.add(cb);
    return () => this.listeners.delete(cb);
  }

  library = {
    tracks: async (q?: LibraryQuery): Promise<TrackRef[]> => {
      let out = this.tracks;
      if (q?.text) {
        const t = q.text.toLowerCase();
        out = out.filter(
          (tr) =>
            tr.title.toLowerCase().includes(t) ||
            tr.album?.toLowerCase().includes(t) ||
            tr.artists.some((a) => a.name.toLowerCase().includes(t)),
        );
      }
      if (q?.artist) out = out.filter((tr) => tr.artists.some((a) => a.name === q.artist));
      if (q?.album) out = out.filter((tr) => tr.album === q.album);
      const off = q?.offset ?? 0;
      return clone(out.slice(off, q?.limit ? off + q.limit : undefined));
    },
    albums: async (q?: LibraryQuery): Promise<LibraryAlbum[]> => {
      let out = this.albums;
      if (q?.text) {
        const t = q.text.toLowerCase();
        out = out.filter((a) => a.title.toLowerCase().includes(t) || a.artist.toLowerCase().includes(t));
      }
      if (q?.artist) out = out.filter((a) => a.artist === q.artist);
      return clone(out);
    },
    artists: async (_q?: LibraryQuery) => {
      const map = new Map<string, { name: string; albumCount: number; trackCount: number }>();
      for (const tr of this.tracks) {
        const name = tr.artists[0]?.name ?? 'Unknown Artist';
        const e = map.get(name) ?? { name, albumCount: 0, trackCount: 0 };
        e.trackCount += 1;
        map.set(name, e);
      }
      for (const a of this.albums) {
        const e = map.get(a.artist);
        if (e) e.albumCount += 1;
      }
      return [...map.values()];
    },
    track: async (id: string) => clone(this.tracks.find((t) => t.id === id) ?? null),
    counts: async () => ({ albums: this.albums.length, tracks: this.tracks.length }),
    addFoldersAndScan: async () => {
      this.simulateScan();
      return true;
    },
    scan: async () => {
      this.simulateScan();
    },
    onScanProgress: (cb: (p: ScanProgress) => void) => {
      this.scanListeners.add(cb);
      return () => this.scanListeners.delete(cb);
    },
    roots: async () => ['/music', '/music/flac'],
    removeRoots: async (paths: string[]) => ({ removed: paths.length }),
    importLyrics: async (trackId: string) => {
      const track = this.tracks.find((t) => t.id === trackId);
      if (!track) return null;
      track.lyrics = '[00:00.50]Signal on the wire\n[00:04.00]Numbers in the rain';
      return clone(track);
    },
    setLyricsOffset: async (trackId: string, offsetMs: number) => {
      const track = this.tracks.find((t) => t.id === trackId);
      if (!track) return null;
      track.lyricsOffsetMs = offsetMs;
      return clone(track);
    },
  };

  private simulateScan() {
    const total = 214;
    let n = 0;
    const step = () => {
      n += 30 + Math.floor(Math.random() * 40);
      const done = n >= total;
      const p: ScanProgress = {
        phase: done ? 'watching' : 'scanning',
        scanned: Math.min(n, total),
        total,
      };
      if (!done) p.currentPath = `/music/${Math.floor(Math.random() * 1e4)}.flac`;
      for (const cb of this.scanListeners) cb(clone(p));
      if (!done) this.later(step, 120);
    };
    this.later(step, 150);
  }

  audio = {
    setEq: async (bands: { freqHz: number; gainDb: number }[]) => {
      this.eqBands = clone(bands);
    },
    listDevices: async () => clone(this.devices),
    setDevice: async (name: string | null) => {
      const dev = (name ? this.devices.find((d) => d.name === name) : undefined) ?? this.devices[0]!;
      if (!this.snapshot.output) return;
      this.snapshot.output = { ...this.snapshot.output, deviceName: dev.name };
      this.emit({ kind: 'output', output: clone(this.snapshot.output) });
    },
  };

  /**
   * Provider catalog search. Only youtube-music has a catalog in the mock —
   * matching the real adapters, every other route rejects so the UI's
   * 'search not available' path stays exercised.
   */
  search = {
    provider: async (route: RouteId, text: string): Promise<TrackRef[]> => {
      await new Promise((r) => setTimeout(r, 140));
      if (route !== 'youtube-music') {
        throw new Error(`search is not available for route "${route}"`);
      }
      const cap = this.routeCaps('youtube-music');
      if (cap && cap.state === 'unauthenticated') {
        throw new Error('YouTube Music is not signed in — sign in to search the catalog.');
      }
      const q = text.trim();
      if (!q) return [];
      const seed = [...q].reduce((a, c) => a + c.charCodeAt(0), 0);
      const suffixes = ['(Official Audio)', '— Live Session', '— Remastered'];
      return suffixes.map(
        (s, i): TrackRef => ({
          id: `youtube-music:mock-${q.toLowerCase().replace(/\s+/g, '-')}-${i}`,
          route: 'youtube-music',
          provider: 'youtube',
          title: `${q} ${s}`,
          artists: [{ name: 'Tessellate' }],
          album: 'Slow Machines',
          durationMs: (150 + ((seed + i * 67) % 180)) * 1000,
          artwork: { url: svgArtwork(seed * 31 + i * 97 + 3), width: 600, height: 600 },
          source: { kind: 'provider', providerItemId: `mock-ytm-${seed}-${i}` },
          availability: 'available',
        }),
      );
    },
  };

  platform = {
    active: async () => this.activePlatform,
    setActive: async (platform: PlatformId) => {
      this.activePlatform = platform;
    },
  };

  private remoteState: RemoteStatus = {
    enabled: false,
    server: { kind: 'off' },
    devices: [
      { id: 'mock-phone', name: 'Pixel 9', pairedAtMs: Date.now() - 86_400_000, lastSeenAtMs: Date.now() - 3_600_000, online: false },
      { id: 'mock-ipad', name: 'Kitchen iPad', pairedAtMs: Date.now() - 7 * 86_400_000, lastSeenAtMs: Date.now() - 3 * 86_400_000, online: false },
    ],
    pairing: null,
    activeOutput: null,
  };

  /** While the mock phone owns playback, transport goes to it, as in the real main process. */
  private routeToMockPhone(cmd: PlaybackCommand): boolean {
    const out = this.remoteState.activeOutput;
    if (out === null) return false;
    const now = Date.now();
    const pos = out.positionMs + (out.playing ? now - out.reportedAtMs : 0);
    switch (cmd.kind) {
      case 'pause':
      case 'resume':
        this.setRemote({ ...this.remoteState, activeOutput: { ...out, playing: cmd.kind === 'resume', positionMs: pos, reportedAtMs: now } });
        return true;
      case 'play':
        this.setRemote({
          ...this.remoteState,
          activeOutput: { ...out, playing: true, queueId: cmd.queueId ?? out.queueId, positionMs: cmd.queueId ? 0 : pos, reportedAtMs: now },
        });
        return true;
      case 'seek':
        this.setRemote({ ...this.remoteState, activeOutput: { ...out, positionMs: cmd.positionMs, reportedAtMs: now } });
        return true;
      case 'setVolume':
        this.setRemote({ ...this.remoteState, activeOutput: { ...out, volume: cmd.volume } });
        return true;
      case 'next':
      case 'previous': {
        const i = this.queue.items.findIndex((it) => it.queueId === out.queueId) + (cmd.kind === 'next' ? 1 : -1);
        const item = this.queue.items[Math.max(0, Math.min(i, this.queue.items.length - 1))];
        if (item) {
          this.setRemote({
            ...this.remoteState,
            activeOutput: { ...out, queueId: item.queueId, positionMs: 0, durationMs: item.track.durationMs, reportedAtMs: now },
          });
        }
        return true;
      }
      case 'stop':
        this.setRemote({ ...this.remoteState, activeOutput: null });
        return true;
      default:
        return false;
    }
  }
  private remoteListeners = new Set<(s: RemoteStatus) => void>();
  private setRemote(next: RemoteStatus): RemoteStatus {
    this.remoteState = next;
    for (const cb of this.remoteListeners) cb(clone(next));
    return clone(next);
  }

  /** Mock phone sync: a fake server on a fixed LAN address and a static QR. */
  remote = {
    status: async () => clone(this.remoteState),
    setEnabled: async (enabled: boolean) =>
      this.setRemote({
        ...this.remoteState,
        enabled,
        pairing: enabled ? this.remoteState.pairing : null,
        server: enabled ? { kind: 'on', port: 47820, addresses: ['192.168.1.20'] } : { kind: 'off' },
        // The mock Pixel connects as soon as sync is on; the iPad stays away.
        devices: this.remoteState.devices.map((d) => ({ ...d, online: enabled && d.id === 'mock-phone' })),
        activeOutput: enabled ? this.remoteState.activeOutput : null,
      }),
    /** Mock handoff: the phone picks up at the computer's position and the computer pauses. */
    handoff: async (deviceId: string) => {
      const device = this.remoteState.devices.find((d) => d.id === deviceId);
      const current = this.snapshot.current;
      if (!device?.online) throw new Error('That phone is not connected. Open Cadence on it first.');
      if (current === null) throw new Error('Nothing is playing to move to the phone.');
      const now = Date.now();
      const s = this.snapshot;
      const positionMs = s.positionMs + (s.status === 'playing' ? now - s.positionAtMs : 0);
      await this.sendCommand({ kind: 'pause' });
      return this.setRemote({
        ...this.remoteState,
        activeOutput: {
          deviceId,
          deviceName: device.name,
          queueId: current.queueId,
          playing: true,
          positionMs,
          durationMs: s.durationMs,
          volume: 0.7,
          reportedAtMs: now,
        },
      });
    },
    reclaim: async () => {
      const out = this.remoteState.activeOutput;
      if (out === null) return clone(this.remoteState);
      const positionMs = out.positionMs + (out.playing ? Date.now() - out.reportedAtMs : 0);
      const next = this.setRemote({ ...this.remoteState, activeOutput: null });
      await this.sendCommand({ kind: 'play', queueId: out.queueId });
      await this.sendCommand({ kind: 'seek', positionMs });
      return next;
    },
    startPairing: async () => {
      const code = '482913';
      const link = `cadence://pair?h=192.168.1.20&p=47820&c=${code}&n=mock`;
      const qrSvg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect width="10" height="10" fill="#fff"/><path d="M1 1h3v3H1zM6 1h3v3H6zM1 6h3v3H1zM6 6h1v1H6zM8 7h1v2H8z" fill="#000"/></svg>`;
      return this.setRemote({ ...this.remoteState, pairing: { code, link, qrSvg, expiresAtMs: Date.now() + 300_000 } });
    },
    cancelPairing: async () => this.setRemote({ ...this.remoteState, pairing: null }),
    revoke: async (deviceId: string) =>
      this.setRemote({ ...this.remoteState, devices: this.remoteState.devices.filter((d) => d.id !== deviceId) }),
    onStatus: (cb: (s: RemoteStatus) => void) => {
      this.remoteListeners.add(cb);
      return () => {
        this.remoteListeners.delete(cb);
      };
    },
  };

  /** Mock lyrics, word-timed: Apple tracks get the catalog's lyrics, other streaming tracks LRCLIB's. */
  lyrics = {
    onSpectrum: (cb: (frame: Extract<CoordinatorEvent, { kind: 'fft' }>) => void) => {
      this.spectrumListeners.add(cb);
      return () => {
        this.spectrumListeners.delete(cb);
      };
    },
    /** Test seam: deliver a synthetic FFT frame to the live lyrics energy follower. */
    emitSpectrum: (frame: Extract<CoordinatorEvent, { kind: 'fft' }>) => {
      for (const cb of this.spectrumListeners) cb(clone(frame));
    },
    find: async (request: LyricsRequest): Promise<LyricsResult | null> => {
      await new Promise((r) => setTimeout(r, 120));
      // Local files keep the "no lyrics" state, so its tools stay exercised.
      if (request.route === 'local') return null;
      const text = '[00:00.50]Signal on the wire\n[00:04.00]Numbers in the rain';
      const word = (text: string, startMs: number, endMs: number) => ({ text, startMs, endMs });
      const lines = [
        { startMs: 500, endMs: 3400, words: [word('Signal ', 500, 1300), word('on ', 1300, 1700), word('the ', 1700, 2100), word('wire', 2100, 3400)] },
        {
          startMs: 4000,
          endMs: 7600,
          words: [word('Numbers ', 4000, 5000), word('in ', 5000, 5300), word('the ', 5300, 5700), word('rain', 5700, 7000)],
          background: [word('(the ', 6600, 7000), word('rain)', 7000, 7600)],
        },
      ];
      return { text, synced: true, lines, source: request.route === 'apple-musickit' ? 'apple-music' : 'lrclib' };
    },
  };

  /**
   * Mock catalog: real CatalogPage structure built from the mock library.
   * Apple Music requires sign-in (matching the real adapter's auth gate);
   * other routes reject so "unavailable" stays exercised.
   */
  catalog = {
    query: async (route: RouteId, request: CatalogRequest): Promise<CatalogPage> => {
      await new Promise((r) => setTimeout(r, 120));
      if (route !== 'apple-musickit') {
        throw new Error(`catalog is not available for route "${route}"`);
      }
      const cap = this.routeCaps(route);
      // Degraded (signed in, lossless unavailable) still browses, as the real adapter does.
      if (cap && cap.state === 'unauthenticated') {
        throw new Error('Apple Music is not signed in — sign in to browse the catalog.');
      }
      const appleTracks = this.catalogTracks;
      const appleAlbums = this.catalogAlbums.map((a): CatalogContainer => ({
          kind: 'album',
          id: `mock-album-${a.id}`,
          route,
          provider: 'apple',
          title: a.title,
          ...(a.artwork ? { artwork: a.artwork } : {}),
          itemCount: a.trackCount,
          ...(a.year !== undefined ? { year: a.year } : {}),
          ...(a.artist ? { subtitle: a.artist } : {}),
        }));
      const songEntries = (list: TrackRef[]): CatalogEntry[] =>
        list.map((track) => ({ kind: 'song', track }));
      const albumEntries = appleAlbums.map((album): CatalogEntry => ({ kind: 'album', album }));
      const artistSlug = (name: string) => name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '');
      const artistNames = [...new Set(appleTracks.map((t) => t.artists[0]?.name ?? 'Unknown Artist'))];
      const artistEntry = (name: string): CatalogEntry => ({
        kind: 'artist',
        artist: { kind: 'artist', id: `mock-artist-${artistSlug(name)}`, route, provider: 'apple', name },
      });
      // The UI sends back the emitted `mock-album-…` / `mock-artist-…` ids.
      const albumById = (id: string) => this.catalogAlbums.find((a) => `mock-album-${a.id}` === id);
      const artistNameById = (id: string) =>
        artistNames.find((name) => `mock-artist-${artistSlug(name)}` === id);
      const trackBySongId = (songId: string) =>
        appleTracks.find(
          (t) => t.source.kind === 'provider' && (t.source.catalogId === songId || t.source.providerItemId === songId),
        );

      switch (request.kind) {
        case 'search':
          // Search answers at a network's pace, so the UI's wait states get exercised.
          await new Promise((r) => setTimeout(r, Math.random() * 220));
          return mockAppleSearch(request.text, this.mockMode, request.limit);
        case 'home':
          return {
            title: 'Listen Now',
            sections: [
              { id: 'recently-played', title: 'Recently Played', entries: albumEntries },
              { id: 'for-you', title: 'Made For You', entries: albumEntries.slice().reverse() },
              { id: 'top-songs', title: 'Your Top Songs', entries: songEntries(appleTracks.slice(0, 8)) },
            ],
          };
        case 'browse':
          return {
            title: 'Browse',
            sections: [
              { id: 'new-music', title: 'New Music', entries: albumEntries },
              { id: 'chart-songs', title: 'Top Songs', entries: songEntries(appleTracks.slice(0, 10)) },
              {
                id: 'stations',
                title: 'Radio',
                entries: [
                  {
                    kind: 'station',
                    station: { kind: 'station', id: 'ra.985484166', route, provider: 'apple', name: 'Apple Music 1' },
                  },
                ],
              },
            ],
          };
        case 'radio':
          return {
            title: 'Radio',
            sections: [
              {
                id: 'stations',
                title: 'Stations',
                entries: [
                  {
                    kind: 'station',
                    station: { kind: 'station', id: 'ra.985484166', route, provider: 'apple', name: 'Apple Music 1' },
                  },
                  {
                    kind: 'station',
                    station: { kind: 'station', id: 'ra.mock-hits', route, provider: 'apple', name: 'Cadence Radio' },
                  },
                ],
              },
            ],
          };
        case 'album':
        case 'playlist':
        case 'libraryDetail': {
          const album = ('id' in request ? albumById(request.id) : undefined) ?? this.catalogAlbums[0];
          const title = album?.title ?? 'Mock Album';
          const tracks = appleTracks.filter((t) => t.album === title).length
            ? appleTracks.filter((t) => t.album === title)
            : appleTracks;
          return {
            title,
            ...(album?.artist ? { subtitle: album.artist } : {}),
            ...(album?.artwork ? { artwork: album.artwork } : {}),
            sections: [{ id: 'tracks', title: 'Tracks', entries: songEntries(tracks) }],
          };
        }
        case 'artist': {
          const name = artistNameById(request.id) ?? artistNames[0] ?? 'Mock Artist';
          return {
            title: name,
            sections: [
              {
                id: 'artist-top-songs',
                title: 'Top Songs',
                entries: songEntries(appleTracks.filter((t) => t.artists.some((a) => a.name === name)).slice(0, 6)),
              },
              {
                id: 'artist-top-albums',
                title: 'Top Albums',
                entries: albumEntries.filter(
                  (e) => e.kind === 'album' && this.catalogAlbums.some((a) => `mock-album-${a.id}` === e.album.id && a.artist === name),
                ),
              },
            ],
          };
        }
        case 'library': {
          const offset = request.offset ?? 0;
          const slice = appleTracks.slice(offset, offset + (request.limit ?? 25));
          if (request.collection === 'songs') {
            return {
              title: 'Library — Songs',
              sections: [{ id: 'library-songs', title: 'Songs', entries: songEntries(slice) }],
              ...(offset + slice.length < appleTracks.length ? { nextOffset: offset + slice.length } : {}),
            };
          }
          if (request.collection === 'albums') {
            return { title: 'Library — Albums', sections: [{ id: 'library-albums', title: 'Albums', entries: albumEntries }] };
          }
          if (request.collection === 'artists') {
            return {
              title: 'Library — Artists',
              sections: [
                {
                  id: 'library-artists',
                  title: 'Artists',
                  entries: artistNames.map(artistEntry),
                },
              ],
            };
          }
          return {
            title: 'Library — Playlists',
            sections: [
              {
                id: 'library-playlists',
                title: 'Playlists',
                entries: [
                  {
                    kind: 'playlist',
                    playlist: { kind: 'playlist', id: 'pl.mock-1', route, provider: 'apple', title: 'Late Night Rotation', isLibraryItem: true },
                  },
                ],
              },
            ],
          };
        }
        case 'lyrics': {
          const track = trackBySongId(request.songId);
          return { sections: [], lyrics: track?.lyrics ?? '' };
        }
        case 'songLinks': {
          const track = trackBySongId(request.songId);
          const album = track ? this.catalogAlbums.find((a) => a.title === track.album) : undefined;
          const artistName = track?.artists[0]?.name;
          const entries: CatalogEntry[] = [];
          if (album) {
            entries.push({
              kind: 'album',
              album: {
                kind: 'album',
                id: `mock-album-${album.id}`,
                route,
                provider: 'apple',
                title: album.title,
                ...(album.artwork ? { artwork: album.artwork } : {}),
                itemCount: album.trackCount,
                ...(album.year !== undefined ? { year: album.year } : {}),
                ...(album.artist ? { subtitle: album.artist } : {}),
              },
            });
          }
          if (artistName) entries.push(artistEntry(artistName));
          return {
            sections: [{ id: 'song-links', title: '', entries }],
          };
        }
        case 'addToLibrary':
        case 'beats':
          return { sections: [] };
      }
    },
  };

  routes = {
    signIn: async (route: RouteId) => {
      const c = this.caps.find((x) => x.route === route);
      if (c) {
        c.state = 'ready';
        delete c.stateDetail;
        c.playback.canPlay = c.playback.canPause = c.playback.canSeek = c.playback.canNextPrevious = true;
        this.emit({ kind: 'capabilities', route, capabilities: clone(c) });
      }
    },
    signOut: async (route: RouteId) => {
      const c = this.caps.find((x) => x.route === route);
      if (c) {
        c.state = 'unauthenticated';
        c.stateDetail = 'Signed out.';
        this.emit({ kind: 'capabilities', route, capabilities: clone(c) });
      }
    },
  };


  app = {
    minimize() {},
    toggleMaximize() {},
    isMaximized: async () => false,
    onMaximizedChange: () => () => {},
    close() {},
    platform: 'linux',
    versions: { electron: '0.0.0-mock', chrome: '0.0.0-mock', app: '0.1.0' },
  };
}
