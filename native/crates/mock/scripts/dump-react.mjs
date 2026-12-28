import { registerHooks } from 'node:module';

// The React sources use TypeScript's bundler-style imports. Node can strip their types, but it
// does not guess extensionless files or the `.js` specifiers TypeScript keeps for `.ts` sources.
registerHooks({
  resolve(specifier, context, nextResolve) {
    const file = specifier.split('/').pop() ?? '';
    if (specifier.startsWith('./') || specifier.startsWith('../')) {
      const candidates = [];
      if (!file.includes('.')) candidates.push(specifier + '.ts');
      if (file.endsWith('.js')) candidates.push(specifier.slice(0, -3) + '.ts');
      for (const candidate of candidates) {
        try {
          return nextResolve(candidate, context);
        } catch {
          // Fall through to Node's normal error for the original specifier.
        }
      }
    }
    return nextResolve(specifier, context);
  },
  load(url, context, nextLoad) {
    const loaded = nextLoad(url, context);
    if (url.endsWith('/apps/ui/src/mock/data.ts') && loaded.source) {
      const source = String(loaded.source).replaceAll('import.meta.env.BASE_URL', '"/"');
      return { ...loaded, source };
    }
    return loaded;
  },
});
const { MockCadenceApi } = await import('../../../../apps/ui/src/mock/MockCadenceApi.ts');

const encoder = new TextEncoder();
function fnv(text) {
  let h = 0xcbf29ce484222325n;
  const prime = 0x100000001b3n;
  const mask = (1n << 64n) - 1n;
  for (const byte of encoder.encode(text)) {
    h ^= BigInt(byte);
    h = (h * prime) & mask;
  }
  return h.toString(16).padStart(16, '0');
}

function normalizeString(text) {
  const demo = text.match(/(?:^|\/)demo-art\/([^/]+\.jpg)$/);
  if (demo) return `demo-art:${demo[1]}`;
  const bytes = encoder.encode(text).length;
  return bytes > 120 ? `#fnv1a64:${bytes}:${fnv(text)}` : text;
}

function normalize(value) {
  if (typeof value === 'string') return normalizeString(value);
  if (Array.isArray(value)) return value.map(normalize);
  if (value && typeof value === 'object') {
    return Object.fromEntries(Object.entries(value).map(([key, entry]) => [key, normalize(entry)]));
  }
  return value;
}

async function dumpMode(mode) {
  globalThis.location = { search: `?cadence_mock=${mode}` };
  const api = new MockCadenceApi();
  try {
    const route = 'apple-musickit';
    const query = (request) => api.catalog.query(route, request);
    return normalize({
      library: {
        tracks: await api.library.tracks({}),
        albums: await api.library.albums({}),
        artists: await api.library.artists({}),
        counts: await api.library.counts(),
      },
      home: await query({ kind: 'home' }),
      apple: {
        browse: await query({ kind: 'browse' }),
        radio: await query({ kind: 'radio' }),
        songs: await query({ kind: 'library', collection: 'songs', offset: 0, limit: 100 }),
        albums: await query({ kind: 'library', collection: 'albums' }),
        artists: await query({ kind: 'library', collection: 'artists' }),
        playlists: await query({ kind: 'library', collection: 'playlists' }),
      },
    });
  } finally {
    api.dispose();
  }
}

const out = {};
for (const mode of ['1', 'demo', 'worst']) out[mode] = await dumpMode(mode);
console.log(JSON.stringify(out, null, 2));
