# Queue & side panel

Queue and side panel govern the right-hand `Queue` (`Up Next`) drawer, track jumping, moving items up/down, removing items, shuffle-mode reorder disabling, mutual exclusion with the docked `Lyrics` panel, layered `Escape` dismissal, and end-of-queue / gapless track advance.

## Sub-features

- `queue-open-close` opens and closes the `Queue` side panel via the PlayerBar `Queue` button or `Q` shortcut `[status: match]`. Evidence: button and Q verified; 20261216-1720 parity 24-queue-panel-settled.
- `queue-reorder-remove-play` jumps to queued items on click/double-click, reorders with `Move up` / `Move down`, and deletes with `Remove from queue` `[status: match]`. Evidence: Move down/up and Remove verified 20261216-1720 parity (rows q4..q7) and Electron DOM; row jump uses the same play command.
- `queue-shuffle-guard` disables manual reorder (`Reorder unavailable while shuffled`) while Shuffle is enabled `[status: match]`. Evidence: both disable Move up/down while shuffled (native 20261216-1720 parity tree disabled True; Electron disabled + title); native help text added, 0.35 opacity matches.
- `queue-lyrics-mutual-exclusion` closes `Lyrics` when `Queue` opens, and closing `Queue` closes the side panel rather than revealing `Lyrics` beneath `[status: match]`. Evidence: L then Queue switches tab; Queue then L; both 20261216-1720 parity and 2000 lyrics runs.
- `queue-escape-and-focus` closes `Queue` on `Escape` and restores focus safely (without leaving Space captured unless appropriate) `[status: match]`. Evidence: Escape closes the queue (native tree gone after frames; Electron panel false); focus return covered by ui-player tests.
- `queue-end-and-gapless` advances cleanly to the next queued track on end (gapless/prefetch) and stops cleanly at end when Repeat is `off` `[status: match]`. Evidence: coordinator tests + 30/30 TLA+ traces pass; real-window natural advance from track 1 (`North Field`) to track 2 (`Cairn`) after 90% seek verified in scripted `cadence-native-verify flow playback`.
- `queue-drag-reorder` reorders upcoming queue items by dragging rows when shuffle is off `[status: match]`. Evidence: real-window pointer drag reorder (`drag` row 2 onto row 3) verified in scripted `cadence-native-verify flow playback`.

## How to get to it (user POV)

- Click `Queue` in the PlayerBar right utility group.
- Press `Q` outside editable text inputs (or inside docked shell / Now Playing).
- Inside `Queue`: click a row to play it, click `Move up`, `Move down`, or `Remove from queue`.
- Press `Escape` while `Queue` is open (even inside Now Playing).

## Driving it with cadence-native-verify

Preconditions:

- Real windows launched with `--music test/fixtures/library`, an album with >= 3 tracks loaded into the queue and playing/paused.

- **Open Queue panel & inspect items.** Run `click --role button --label "Queue"`, wait for `Up Next` or `Queue` panel, capture `queue-open.png` and `tree`. Current track highlights accurately and upcoming tracks list in order.
- **Move item up and down.** Locate `Move down` on the first upcoming row (`find --role button --label "Move down" --nth 0`), click it, confirm row swaps with next track; click `Move up` to restore.
- **Remove item from queue.** Locate `Remove from queue` (`find --role button --label "Remove from queue" --nth 0`), click it, confirm item disappears and remaining rows shift up without focus loss.
- **Verify shuffle reorder guard.** Click `Shuffle` on PlayerBar while `Queue` is open; `Move up` / `Move down` controls disable (or show disabled state/title matching Electron). Disable `Shuffle` to restore.
- **Verify mutual exclusion with Lyrics & Escape priority.** Open `Lyrics` (`click --role button --label "Lyrics"`), then open `Queue` (`click --role button --label "Queue"`): Lyrics unmounts/switches to Queue. Press `key --name "Escape"`: side panel closes completely instead of falling back to Lyrics.
- **Verify track end -> next track & end-of-queue.** Seek near the end of a track (`Seek` at `96%` width) with `Repeat: off`, wait 3s, confirm seamless advance to next track (or `Stopped` state on last track).

## Gotchas

- `Queue` and `Lyrics` share a single right side panel in the docked shell (`Queue` takes precedence when opened, and closing it closes the whole panel). In full-screen Now Playing, `Up Next` sits in the right column when `Queue` is active and closes on `Escape` before Now Playing itself closes.
- When focused inside `Move up` / `Move down` / `Remove from queue`, removing a row must move focus cleanly rather than dropping focus onto `body` or triggering `Space` on an unintended button.
