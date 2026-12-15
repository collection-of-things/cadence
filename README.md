# Cadence

An open-source desktop music player: Castlabs Electron shell, React + Vite +
TypeScript UI with PixiJS/WebGL2 visuals, and a Rust audio service (FFmpeg
decode into one PCM graph, FFT, CPAL output). Local library (FLAC/WAV/MP3/
ALAC) is first-class; Apple Music, YouTube Music and Spotify attach as
honest, capability-reporting routes.

Architecture decision record: see the council v3 design this prototype
implements (docs/prototype-v1.md links to it).

## Layout

- `packages/protocol` — shared contracts: tracks, queue, routes,
  capability records, coordinator events, audio-service JSON-RPC.
- `apps/desktop` — Electron main: shell, coordinator, library, adapters, IPC.
- `apps/ui` — React renderer: now-playing, library, queue, visuals.
- `apps/web`: the landing page (React + Vite). `pnpm --filter @cadence/web dev` under `portless`.
- `apps/mobile`: Expo phone app: pairs over Wi-Fi, remote control, plays the queue on the phone (see its README).
- `services/audio` — Rust binary: decode -> PCM graph -> FFT -> CPAL.
- `scripts/` — fixtures + verify.
- `test/fixtures/library` — checked-in chirps for isolated Electron verification.
- `test/fixtures/generated` — generated Rust probe fixtures, gitignored.

## Quick start

```bash
pnpm install
pnpm build            # typecheck + build all packages
cargo build           # Rust audio service
pnpm verify           # all checks incl. Rust tests + headless playback probe
pnpm dev              # launches Electron dev (needs a display)
```

## Apple Music on macOS (and Windows)

Apple Music streams Widevine-protected audio. On macOS and Windows, Apple's
license server only grants licenses to an Electron build with a **production
VMP signature** from Castlabs EVS. Castlabs' prebuilt Electron (installed by
`pnpm install`) carries only a development signature, so without this step
Apple Music signs in and browses but every song is refused with
"Apple Music refused the playback license" (`MEDIA_LICENSE`, -42585).
Linux has no such requirement.

One-time setup with your own (free) Castlabs EVS account:

```bash
python3 -m venv ~/.local/share/cadence/evs-venv      # Homebrew Python blocks global pip
~/.local/share/cadence/evs-venv/bin/python -m pip install --upgrade castlabs-evs
~/.local/share/cadence/evs-venv/bin/python -m castlabs_evs.account signup   # or: account reauth
pnpm dev
```

On macOS and Windows, the desktop launcher uses the dedicated EVS environment
above or `CADENCE_EVS_PYTHON` to check Electron on startup. After a reinstall,
EVS reuses a cached signature when possible. Otherwise it can upload the
Electron binary to Castlabs for signing using your saved login. Set
`CADENCE_VMP_AUTO_SIGN=0` to skip this step.

If signing fails, Cadence still starts. Run `pnpm vmp:sign` for diagnostics,
reauthenticate with the EVS client if needed, then run `pnpm vmp:sign --check`
and restart Cadence.

## Audio-reactive lyrics

Word-synced lyrics use the music’s frequency levels to vary the lift and glow
of sung words. Cadence processes these levels in memory and saves no audio.
When levels are unavailable or reduced motion is enabled, lyrics follow the
timing file alone.

Apple Music uses Web Audio for this effect by default. Set
`CADENCE_APPLE_LYRIC_AUDIO=0` to disable analysis and keep direct playback
when EQ is flat and no context rate is configured.

## Verification

For real Electron UI, playback/audio, restore, and authenticated Apple Music
checks, follow [verify-cadence](.agents/skills/verify-cadence/SKILL.md). It runs on
a private display and PipeWire core without closing the user's app or changing
its audio. The guide distinguishes readiness, playback proof and mock captures.

`pnpm verify` runs the checks in [scripts/verify.sh](scripts/verify.sh). Its Electron
smoke step can be skipped when the listed system tools are absent, so a final
PASS alone does not prove Electron ran. Read the step output and run the skill's
selected flows for end-to-end evidence. Harness regression tests are a separate
`cadence-verify selftest` command; authenticated provider flows are opt-in.

Any development server must run through `portless`. The isolated verification
helper uses the built UI and needs no server.
