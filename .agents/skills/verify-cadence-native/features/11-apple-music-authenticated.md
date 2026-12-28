# Apple Music authenticated

Apple Music authenticated verification proves signed-in browsing, search, library access, and real DRM playback in the native app's muted Electron sidecar using a read-only copy of the user's `Partitions/provider-apple` session while the user's profile is completely idle.

## Sub-features

- `apple-vmp-signature` confirms bundled/workspace Electron passes Widevine VMP signing (`node scripts/vmp-sign.mjs --check`) `[status: match]`. Evidence: node scripts/vmp-sign.mjs --check and doctor passed.
- `apple-session-isolation` copies only `Partitions/provider-apple`, optional `Local State`, and optional `WidevineCdm` read-only after confirming `apple-session-status` reports `inUse: false` `[status: match]`. Evidence: apple-session-status inUse false; copy contained only Partitions/provider-apple, Local State, WidevineCdm; copied profile removed after.
- `apple-browse-and-library` loads signed-in Apple Music `Listen Now`, `Browse`, `Radio`, `Apple Library`, playlists, and `LibraryButton` status without sign-in prompt `[status: match]`. Evidence: signed-in Listen Now playlists, Browse Top Albums/Playlists/Songs, Apple Library tabs and songs without a sign-in gate (20261216-2300-apple-native evidence).
- `apple-search-and-detail` performs live Apple Music search, opens an Apple album/playlist detail page, and queues/starts a track `[status: match]`. Evidence: TopBar Apple search returned live results (20261216-1720 parity 29-apple-search); signed-in playlist detail loaded tracks and Play started the queue; Add to Library saved-state not exercised.
- `apple-playback-muted-proof` plays an authenticated Apple Music track silently (`allMuted: true`, `silentMode: true`) while proving real sidecar audio activity (`anyAudible: true`) and advancing playhead position (`> 2s`) `[status: match]`. Evidence: PlayerBar Pause, Psycho CEO, elapsed 0:06→0:11 over 3.2s; sidecar silentMode true, allMuted true, anyAudible true, audibleCount 1 (pos-proof.json, apple-playing.png/tree).
- `apple-rapid-control` keeps the newest choice when another song is picked 0 to 2 s into a start (6 of 6), keeps a pause pressed 0 to 1 s after a song starts (4 of 4), and lands a seek made while playing or starting `[status: match]`. While a song loads, Play is dimmed and cannot pause it, as in Electron. Evidence: silent run on 2026-12-20 with a copied session, since deleted; resume checked in a real window (3 of 3, about 0.1 s). Seeks again on 2026-12-24, the same way: one lands in 0.3 s, of seven quick ones the last lands and the others end in under 0.1 s, also while paused, into another song and near the end, and the volume came back each time. `flow apple-seek` covers a MusicKit that never answers.
- `apple-playback-negative-control` proves `anyAudible: false` and static position when paused or not playing (preventing false-positive playback proofs) `[status: match]`. Evidence: before playing: silentMode true, allMuted true, anyAudible false, audibleCount 0, position 0:00 (neg-control.json, apple-listen-now.png).
- `spotify-youtube-auth-blocked` records playback on a real Spotify or YouTube Music account as not verified: those sessions are never copied `[status: blocked]`. YouTube Music without an account, and signed in against the made-up service, are in [Feature 12](./12-youtube-music.md).

## How to get to it (user POV)

- Switch `Music service` to `Apple Music` in the sidebar when signed in (`+` badge absent, playlists populated under `Playlists`).
- Browse `Listen Now`, `Browse`, `Radio`, or `Apple Library`, or search in TopBar (`Search Apple Music`) / `Sources`.
- Play any Apple Music track or album (`Play` on card/detail or track row).

## Driving it with cadence-native-verify

Preconditions:

- `node .agents/skills/verify-cadence-native/helpers/cadence-native-verify doctor` passes with `VMP signature: true`.
- `node .agents/skills/verify-cadence-native/helpers/cadence-native-verify apple-session-status --json` reports `inUse: false` (never copy while `inUse: true`).
- Read-only session copy created via `apple-session-copy --dest "$APPLE_TMP"`, used with `--user-data "$APPLE_TMP" --sidecar-status` (`CADENCE_SILENT=1`).

- **Copy Apple session safely & verify VMP.** Run `apple-session-copy --dest "$APPLE_TMP"` and confirm only `Partitions/provider-apple` (+ optional `Local State`, `WidevineCdm`) exists inside `$APPLE_TMP`.
- **Negative control (paused/idle sidecar).** Launch `--app native --user-data "$APPLE_TMP" --sidecar-status --run-dir "$RUN_APPLE"`. Switch to `Apple Music`, wait for `Listen Now` ready (`wait --text "Listen Now"` or `Library`), run `sidecar-status` and capture `neg-control.json` + `apple-listen-now.png`. `sidecar-status` shows `silentMode: true`, `allMuted: true`, `anyAudible: false`.
- **Browse Apple Library & search.** Open `Browse`, `Apple Library`, and a TopBar `Search Apple Music` query; open a catalog detail page, verify tracks list and `Add to Library` / saved state renders properly; capture PNGs and trees.
- **Play Apple Music track silently & capture positive proof.** Click Play on an Apple Music track. Wait until PlayerBar displays `Pause`, then wait ~3 seconds, sampling `sidecar-status` and PlayerBar elapsed time before and after. Capture `pos-proof.json`, `apple-playing.png`, and `apple-playing-tree.json`. Confirm `sidecar-status` reports `silentMode: true`, `allMuted: true`, `anyAudible: true`, and elapsed position advanced cleanly without any sound reaching speakers.
- **Cleanup & remove copied session.** Run `cleanup --run-dir "$RUN_APPLE"` and immediately `rm -rf "$APPLE_TMP"`, keeping `verify-runs/native/.../evidence/` intact.

## Gotchas

- Never copy `~/Library/Application Support/cadence` if `inUse` is `true` or `SingletonLock` points to a live PID; stop and ask the user to quit Cadence first.
- Never copy `Partitions/provider-spotify` or `Partitions/provider-youtube` — Spotify and YouTube Music authenticated playback remain `blocked` without session copy permission.
- `CADENCE_VERIFY_SIDECAR_STATUS` writes snapshots on sidecar status transitions / polling; wait briefly after `Pause` renders so `webContents.isCurrentlyAudible()` catches up and flips `anyAudible: true`.
- Both `--user-data "$APPLE_TMP"` and `CADENCE_SILENT=1` must stay set for the entire run; never trigger audible speaker playback.
