# YouTube Music

YouTube Music is a service like Apple Music: its own home, library, playlists, search, artist and album pages in Cadence. It can be browsed and played without an account; signing in adds the listener's library. The Electron app has the same adapters but no such pages, so there is nothing to compare with.

## Sub-features

- `youtube-sign-in` opens Google's page in a window that closes by itself once the listener is signed in, and takes them to YouTube Music, or leaves them on the YouTube Music page they were on. Closing it early goes back to `Sign in`; a second press brings the same window forward; a song goes on playing `[status: intentional difference]`. Evidence: `flow youtube` → `youtube-sign-in-cancelled`, `youtube-sign-in-finishes-itself`.
- `youtube-sign-out` (Sources or Settings) forgets the session and leaves the service open without an account `[status: intentional difference]`. Evidence: `youtube-sign-out`.
- `youtube-library` lists liked songs, songs, albums, artists and playlists, loading long lists in stretches `[status: intentional difference]`. Evidence: `youtube-library`, `youtube-liked-songs`.
- `youtube-search` finds songs, artists, albums and playlists from the top bar, signed in or not `[status: intentional difference]`. Evidence: `youtube-search-artist-album`, `youtube-search-no-match`.
- `youtube-errors` says what went wrong and offers `Try again` when a reply fails or cannot be read `[status: intentional difference]`. Evidence: `youtube-errors-offer-retry`.
- `youtube-ads` says `Ad from YouTube Music` in the player bar while YouTube plays an ad before a song, as it does without Premium; the song's clock stands still meanwhile `[status: intentional difference]`. Evidence: `youtube-ad-is-named`.
- `youtube-seek` goes where the seek bar is dropped, also for a song from Home, which has no length until its page says so. A place chosen during an ad, or a song resumed behind one, stays on the bar until the song plays from there `[status: verified live, signed out]`. Evidence: `youtube-seek`, `youtube-seek-after-ad` and `youtube-seek-during-ad`; the real site on 2026-12-23.
- `playing-from` shows the mark of the song's service in the player bar while another service is open; pressing it goes there `[status: intentional difference]`. Evidence: `playing-from-another-service`.
- `youtube-real-account` is signing in, library and Premium playback on a real account `[status: blocked]`: only the user can check it, and their session is never copied.

## How to get to it (user POV)

- Choose `YouTube Music` in the service switcher, or press `⌘2`.
- Click `Sign in to YouTube Music` at the foot of the sidebar, or `Sign in` on a library page, in `Sources` or in Settings › Accounts.

## Driving it with cadence-native-verify

Preconditions:

- None for the flow: `cadence-native-verify flow youtube` brings its own YouTube Music.

- **See it without an account, for real.** `launch --app native --offscreen`, `key --name 2 --cmd`, then `wait --text "Home"`. The shelves come from music.youtube.com. Search from the top bar, open an artist and an album, and play a song: this shows whether YouTube has changed the shape of its replies.
- **See a signed-in state.** Mock scenes `youtube-home`, `youtube-explore`, `youtube-library`, `youtube-playlists`, `youtube-search` and `youtube-signed-out`, or a flow with `fake: {}`.

## Gotchas

- There is no official API. A reply Cadence cannot read is an error with a retry, never an empty page.
- The sidecar starts when a service first needs it, so `app.fake()` works only after YouTube Music or its Sources card has been used.
- Without an account, live YouTube often puts a 15 to 30 second ad before the first song. The position stays where the song will start, 0:00 for a new one, until it ends; that is not a failed start.
- The sign-in window is separate from the hidden player page and shares its session. Google decides when sign-in is done; the window goes when it lands on music.youtube.com.
