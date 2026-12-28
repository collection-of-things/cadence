# Settings & devices

Settings and devices cover all 7 Settings sections (`Accounts`, `Library`, `Audio engine` [10-band EQ + Reset EQ + Fidelity mode + ReplayGain + Output device], `Player` [Arrow key skip + Lyrics in Now Playing], `Appearance` [Accent colour swatches + Window controls + Moving background], `Phone` [Phone sync + pairing code + Paired phones], `About`) as well as the PlayerBar `Play on` `DevicePicker` menu.

## Sub-features

- `room-light` in Appearance changes the whole window. Choose Ember, Stereo or Grove, then Replay welcome. Check the selection across a restart with `flow welcome`. [status: intentional difference]

- `settings-sections-nav` switches across all 7 sections (`Accounts`, `Library`, `Audio engine`, `Player`, `Appearance`, `Phone`, `About`) via `Settings sections` nav `[status: match]`. Evidence: all 7 sections visited 20261216-1720 parity; compact nav fixed and tested.
- `settings-accounts-library` shows provider account statuses/Sign in/Sign out (`Accounts`) and local folder roots + `Add folder` / `Rescan` / `Remove <root>` plus the `Cache` group (`Offline & artwork cache` usage out of 64 MB and `Clear cache`) (`Library`) `[status: match]`. Evidence: Library folders/counts/Rescan/Add folder/Remove match; `Cache` usage and `Clear cache` verified in `flow cache` (`cache-settings-clear`).
- `settings-audio-engine` adjusts 10-band EQ (`EQ <hz> Hz` +/-12 dB + `Reset EQ`), `Fidelity mode`, `ReplayGain`, and `Output device` selector `[status: match]`. Evidence: EQ drag + Flat reset, Fidelity/ReplayGain text, Output device options (System default + null-sink (default)) match; provider-engine Spotify differences are intentional.
- `settings-player-prefs` sets `Arrow key skip` (`5s`/`10s`/`15s`/`30s`), `Lyrics in Now Playing` and native's own `Now Playing style`, taking effect immediately and persisting `[status: match]`. Evidence: Arrow key skip options and Lyrics in Now Playing rows match; toggle behavior covered by ui-settings tests.
- `settings-appearance-prefs` sets `Room light` (`Ember`/`Stereo`/`Grove`), `Zoom`, `Moving background` and, outside macOS, `Window controls` (`Windows`/`macOS`), and replays the welcome `[status: native design]`. The room replaces Electron's `Accent colour`; the old choice stays in the preferences file untouched. Evidence: `flow settings`, and `player_and_appearance_choices_are_kept` in `ui-settings`.
- `settings-phone-and-about` toggles `Phone sync`, displays 6-digit `Pairing code` / removes paired phones, and displays version/build info in `About` `[status: match]`. Evidence: Phone sync/listening address/Pair a phone/QR/code/expiry match (20261216-2110-phone-native/electron 32-pairing; group gap fixed, test phone_groups_stack_without_a_gap); About shows Cadence 0.1.0 only (intentional: no Electron/Chromium in native).
- `playerbar-device-picker` opens `Play on` menu from PlayerBar device button and lists this Mac plus paired phone devices (`Escape` dismissal) `[status: match]`. Evidence: Play on menu items This computer / Set up phone sync match and Escape closes (20261216-1720 parity 31-device-picker; 20261216-2110).

## How to get to it (user POV)

- Click `Settings` in the TopBar, then choose a section in the left `Settings sections` nav.
- Click the `Play on` / speaker device picker button in the right side of the PlayerBar.

## Driving it with cadence-native-verify

Preconditions:

- Real windows launched with `--music test/fixtures/library` and `CADENCE_SILENT=1` (never change the host's default OS audio output device).

- **Walk all 7 Settings sections.** Click `Settings` (`click --role button --label "Settings"`), then click each section in `Settings sections` (`Accounts`, `Library`, `Audio engine`, `Player`, `Appearance`, `Phone`, `About`), capturing `snap` and `tree` for each.
- **Test Audio engine EQ & Reset without audio output change.** In `Audio engine`, inspect `Engine EQ`, drag one `EQ <hz> Hz` slider, verify value updates, click `Reset` (`Reset EQ`), confirm all bands return to `0 dB`; inspect `Fidelity mode` and `ReplayGain` toggles; read `Output device` options WITHOUT switching OS default output.
- **Test Library Rescan & Root list.** In `Library`, verify seeded root appears with `Remove <root>`, click `Rescan`, verify disabled/scanning progress feedback completes cleanly.
- **Test Player & Appearance preferences + Persistence.** In `Player`, change `Arrow key skip` to `15s` and toggle `Lyrics in Now Playing`; in `Appearance`, press `Stereo` under `Room light`, confirm the sidebar row, toggles and Play change at once, capture `settings-stereo.png`.
- **Inspect Phone & About & DevicePicker.** In `Phone`, capture UI with sync off/on (check pairing code formatting when enabled); inspect `About` text; exit Settings and open `Play on` (`find` DevicePicker trigger on PlayerBar -> `click`), capture `device-picker.png`, press `Escape` to dismiss.

## Gotchas

- Never mutate the user's real OS audio output device or system volume! Inspect `Output device` list and test app preference/selection safely inside the `--null-sink` / `CADENCE_SILENT=1` session only.
- On macOS Electron (`WindowControls.tsx`), window control placement may be hidden under native traffic lights or conditioned on `windowControlStyle`; verify exact Electron parity for the `Window controls` setting on macOS!
- Check where user preferences (`prefs`) persist in Native (`settings.json` / `ui_prefs`) vs Electron (`localStorage`) so restart parity in Feature 10 covers them cleanly.


## Round 2: About

- About now shows the same three rows as `SettingsView.tsx`: Cadence (version), Electron (`Not running in Electron` fallback), Chromium (`Unknown` fallback). Test `about_shows_the_three_react_rows` (ui-settings); real-window `verify-runs/native/20261217-0245-final-native/evidence/about.png`.
