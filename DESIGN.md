# Cadence design rules

Rules learned from the user's design decisions. Each carries its reason and
the words it came from. Motion implementation details live in
`apps/ui/src/motion.css` (its header lists the house motion rules).

## Sideglow experiment

This branch explores a different identity for the native player. These are design
choices for the experiment. The dated user decisions below still apply.

- **A record leaves light behind.** Three offset discs are the app icon, the
  sidebar mark and the starting point for the first listen. The spindle opens
  onto a working window. A normal launch only separates the edges in the
  sidebar, over 95 ms. There is no splash screen or launch sound.
- **The frame is black, and the pages have the colour.** The window's edge, the
  sidebar and the lyrics and queue panel are one black, `#050506`, the same in every
  room: the sidebar is what stays put while everything beside it changes, and the
  lyrics and the queue are read for minutes. Behind every page lies a field of light.
  No grey card and no outline around the page. Space, type and a hairline separate
  things. What has to stand out is a small deliberate step up in brightness: the row you
  are on, a button, a search field. A cover has a thin light edge, so that a black
  cover still ends somewhere.
- **Behind the pages is one large piece of silk, lit from its subject.** Folds in the open
  cover's own colours reach all four edges and corners of the page, behind the lists and the player too.
  They are brightest beside the cover, and the light belongs to the head of the page: it is there
  over the whole width beside the cover, the title and Play. Where the rows begin it has fallen to
  a very dark shade of the same colour, and it stays there to the bottom. The fall is long and soft, so
  that nobody can say where it is. No large part of a page is plain black: the last corner still has the
  cover's colour and a hint of a fold. It is never a flat tint, and never a second band
  as strong as the one at the cover. The cover is always the strongest thing on its page. The folds
  sway slowly while music plays. It is one picture for the whole app and never leaves: a page changes
  over it, and it moves to where the next page has it. To the other side its folds smooth out on the
  way and new ones come up there, while the page stays lit. Pages without a sleeve have it from a corner, about a third as bright there, and it falls slowly over
  their whole height. Silver is
  for covers without colour.
- **Every page is lit from where its subject is.** Home from its album of the day, an
  album or playlist from its sleeve, an artist from the upper left, across from their photograph, a search from
  its best match, Songs, Albums and Artists from the far upper corner, clear of the names,
  and Settings from the right with less of it.
- **The field stays where it is while a page scrolls.** A page that scrolls is paper moved
  over a light. But the end of the head goes up with the page, so the rows bring their own dark along,
  and a page that is far down is dark and calm all over. Back at the top the light is back. Both ways
  it follows the scroll, and a jump or a new page is a quick fade.
- **An artist's picture ends in the dark.** Its foot melts into the near-black that the songs stand on.
  A wide one covers the head; beside a square one the folds stand in the empty part at the left, darker
  than on an album, and quiet where the picture's near edge dissolves.
- **The field moves slowly, with the music and only with it.** It takes about half a minute to
  look different. It comes to rest when the music pauses and stands still, as good to
  look at, with Reduce Motion or without "Moving background". The beat belongs to Now Playing.
- **A picture made of light is folded glass.** The sleeve of Favourite Songs, the rooms'
  previews and the welcome are sheets with bright edges, some crisp and some out of
  focus. They are pictures, with an edge. Nothing on a page throws a light of its own:
  two lights would fight.
- **What matters is brighter, not bigger or boxed.** Four steps of neutral text,
  far enough apart to see the order at a glance: the title, what you act on, what
  explains it, what you rarely read. All of them are white with some of it let through, so
  they take on the light they stand in. The last still has 4.5:1 on the brightest that the
  field gets where words are, under the pointer's row too. Only a page's own title, its
  facts and covers stand in the brighter spot at its light, and they have 4.5:1 there.
- **What plays lights the app, the room marks the way, and the service signs its
  name.** Every coloured thing belongs to one of the three:
  - **A cover** lights the field. An album's or playlist's page is in its own
    cover's colours, and every other page in those of the song that is on, which pour into the
    next song's. So the app looks like what you listen to, and an album you open looks like
    itself. A cover of black and white is lit in silver, and a pale one in pale light: cream stays
    cream. The room's light is only there until something has played.
    A cover also colours what is playing in its own page's list.
  - **The room** (Ember, Stereo or Grove, chosen by the listener) colours what has to look
    the same whatever plays: the icon of the row you are on in the sidebar,
    switches, the field with the cursor in it, what is playing in a list, a star or
    shuffle that is on, and the seek bar while music plays.
  - **The service** colours its tile, its name over a page title and the sign-in
    button in the sidebar. Nothing else. Local Files has no brand: its tile and its
    name are cream paper.

  This replaces the "Accent colour" setting. The old choice stays in the
  preferences file, because the current app still reads it.
- **Play is paper.** The large Play button has the pale colour of a record's
  label, in every service and on every page, so it is found without reading and
  never has to fight a cover. The one button on an empty page and the chosen one of
  a few tabs are the same paper. Nothing else in the app is a solid pale shape.
- **Where you are is a plate, what is on is a colour.** The row you are on in the
  sidebar and in Settings stands on a dark plate with a fine lit upper edge, and has
  no colour but its icon's. The playing song has a coloured title and moving bars, and
  no plate, so the two never look alike. No stripes in a list: space and
  the pointer's row are enough.
- **The sidebar has a style (native app, a trial).** Settings › Appearance › Sidebar. Classic is the default.
  Neat is Classic with one plate that glides, signs that fill in where you are, and shut groups that keep
  their covers in the head. Spaces gives each service a place of its own beside the others, reached with two
  fingers sideways or its tile at the foot, with pages as signs and albums as covers. Stack is a pile of
  records seen from the side, each spine in its cover's colour. All of them are black, open the
  same menu under the service's name, and reach every page.
- **Records are square, people are round.** An album stands in its sleeve with
  the record showing at the side, and the record comes out while it plays, on its
  page and on every shelf. A playlist has its songs' covers behind it. An artist is
  a round picture in lists and a photograph on their page, with no record.
- **A home page starts with one thing, large.** Local Home offers an album of
  the day and a way to pick another. Listen Now and YouTube Music show the first
  thing the service itself put first, and the rest of that
  shelf follows in the service's order. Never reorder, hide or replace what a
  service recommends. A search starts with its best match in the same way.
- **Songs, Albums, Artists and Settings are quiet.** They are for finding things, so their
  light is further away and a little lower, and their words come first. It reaches all of the page there too.
- **What floats is glass, and small sleeves share it.** The player, the menus, the top
  bar's buttons and search, notices, and a panel that lies over the page are
  pieces of one material, thin for a button and thick for a menu. A field or a pill
  that lies in the page and scrolls with it is not glass, and glass never lies in
  glass: what is on it is ink, or a plain light patch for hover and for what is on.
- **Glass takes its colour from what is behind it.** No tint of the room, the
  service or a cover is added. It darkens a bright picture just enough for white
  words, and keeps its colours full. Over black it is a dark surface that its lit
  edge and its shadow set apart. With Reduce Transparency it is a solid dark surface
  with the same edge.
- **Glass opens out of what opened it.** A menu grows from its button and what is on it
  comes up when the glass is most of the way there. Pieces that belong together, as in
  Islands, part and join again. Words on glass are never stretched.
- **A cover needs no box. How covers look is the listener's choice (a trial).** Settings › Appearance ›
  Album covers, with a small picture of each. Clean is the default. Without a tile: Clean is the cover, a soft shadow and quiet
  words. Vinyl has a sleeve's sharp corners, large titles of up to two lines and wide gaps, and the
  record slides out under the pointer. Soft has very round corners and centred words. With one: Tint
  runs the cover into a foot in its own deep colour (near-black where the cover has none, never grey), and Plate shows nothing until the
  pointer brings up a plate in the cover's colour, around smaller and denser covers. The choice holds on Home,
  in search, in grids, on the artist page and for the large first card.
- **Covers and their words stand on the page's edge.** A cover's left side is under the section title's
  first letter, and a grid ends at the page's right side. What a card has around it (shadow, plate, focus ring) reaches
  out over that edge and is never cut. A large window has covers up to a fifth larger, not only more of them.
  People are round and bare in every look, with their names centred.
- **The player has six styles, and the listener picks.** Settings › Appearance
  shows a small picture of each, and a choice is there at once.
  Capsule (the default) is one line, as in Apple's own Music.
  Islands parts it into the song, the transport and the rest. Classic is the tall bar with the
  large cover. Slim is one thin line under a seek line of its full width. Pocket is small, in the
  corner. Trail lets the song's cover roll along the top edge, with the room's light behind it.
  They differ in place and size, never in what they can do. What has no room
  goes on the card behind the three dots, and never away.
  In Capsule, Islands and Pocket the Play button is a plain sign, as on macOS;
  in the others it is paper.
- **The player is part of the page's space, not of the window's edge.** Every style stands 20 points
  above the lower edge of the page and, in a large window, as far from its sides. Capsule and Trail take
  the whole width up to 1080 and 1240 points, and then a little under half of what is left, so they still stand free. The
  seek line gets most of what a wide window adds.
- **A short shelf fills its row.** Covers grow, up to a third, until the row
  is full. They do not grow on a page where that would push the next shelf below
  the window.
- **Light has no edge and no rings, and its shades are dark, not grey or brown.** It is
  mixed the way eyes see colour (Oklab), with fine grain. Behind the pages it has the cover's
  hues and how strong they are there, softened, never the strongest a screen can show. As it gets
  weaker its weaker parts go out first, so orange ends in a deep red and not in brown. A light that
  changes into a colour across from its own goes out and comes back, instead of through grey.
- **Pages change over a light that goes on.** The page that leaves is gone in a
  tenth of a second and the next one comes up in two, while the light moves behind both. The
  window never goes dark between two pages, two pages of words are never read at once, and
  turning back halfway goes on from what is on screen.
- **Play is an explicit choice.** Offer the first available song by name.
  Opening a player without a song and skipping the tour are both silent.
  Replay the tour from Help or Settings › Appearance.
- **Move the object the listener touched.** A sleeve travels between shelf
  and album with its record inside. A song picked with the pointer sends its
  cover to the bar. A new direction takes over a flight in progress. Navigation shortcuts,
  search and automatic advances do not trigger a flourish. With Reduce
  Motion, show the destination in place. Never require a gesture to finish
  before accepting more input.
- **Pages may fade over each other; small parts may not.** A menu leaves in half
  the time it came. A sidebar section opens and shuts at its lower edge, over
  nothing. Tabs change at once. A word stays where it is when a mark appears
  beside it.

## Principles

- **Cadence follows Apple's interface and motion conventions (macOS / iOS) on every platform, Windows and Linux included. Never adapt the UI to the host OS's look.** The one exception is the window controls: traffic lights on macOS, overlay controls elsewhere, as the shell already does.
  Why: the app should feel Apple-native even on other devices.
  <!-- 2026-11-28: "this app should feel apple native (even on other devices)" -->

- **Each music service feels slightly distinct, inside one Cadence (native app). What differs: its mark and the shape of it, its name in its own colour over page titles, the names it uses for its own pages, and its home layout. What never differs: type, spacing, controls, and the relationship between the playing artwork and the controls. Never tell services apart by colour alone.**
  Why: the listener should notice which service they are in without the app turning into three themes.
  <!-- 2026-12-23: "slightly more apparent which client the user is in so they should feel slightly distinct to each other" -->

- **Choosing a service is a menu under the service's own name, never a left-right pill (native app).**
  Why: a pill with sides reads as a toggle, and does not grow past two.
  <!-- 2026-12-23: "I do not like how it is right now with this left right pill treatment. It doesn't really look like a switcher" -->

- **Now Playing has five styles, and the listener picks (native app). Gallery (the default) frames the cover with its player under it and the lyrics beside it. Verse gives the page to the lyrics and keeps the cover small, in a glass pill with the player. Deck sets the queue's covers in a row, the lyrics under them like captions, and the player along the bottom edge. The styles differ in where the cover, player and lyrics stand, never only in colour.**
  Why: people open this page for different things: the cover, the words, or what comes next.
  <!-- 2026-12-23: "create three different prototypes … there should also be a switcher for this for the user. Try different variations of how you place the album cover and the player and the lyrics and how the gradients work with them" -->

- **Two more styles make the cover the room itself, after Cider's Sonoma and Solarium (native app). In Shore the cover reaches the window's edges at the left and ends in a round bay of the liquid. The lyrics stand along that shore, the sung line nearest, and the player is a small glass card over the cover that opens into its controls under the pointer, for the keyboard and while paused. In Atrium the cover is as high as the window, and everything else is on one sheet of glass at the right that grows out of the player for the lyrics or the queue.**
  Why: Cider's two views show how good a cover is at full size, but scatter the controls over four corners and hide part of the cover behind a long bar. Here each has one piece of glass with everything on it.
  <!-- 2026-12-26: "make two more views in Now playing, that's similar to cider's Sonoma and Solarium … use those as reference to make something similar but one that's way better and fits our current app." -->

- **The cover in Now Playing is a framed object with an edge and a shadow. It never melts into the background or fills half the page. Shore and Atrium are the exception: the melting is what they are, and the user asked for them by name. There the cover is whole in its middle, has its full colours, and ends in a wide, even fade with no edge or band to see.**
  Why: the user disliked the faded cover.
  <!-- 2026-12-23: "I do not like the album treatment that we have right now, album cover, in the now playing page" -->

- **The colours behind Now Playing are folded glass that keeps flowing while music plays: a few large, soft-edged bodies of the cover's colours, over deep shades of them. It always has real light and real dark, and it is a joy to look at. It stays calmer and darker where words stand. The pages have its quieter sister behind them, see "Behind the pages" above.**
  Why: this field is the heart of the page. Four soft blobs looked basic, and even, middling tones looked dull however true they were.
  <!-- 2026-12-23: "make the gradients look and feel more vibrant … higher fidelity and they should move as well and they should look sort of like glassy or liquidy sort of gradients … flow very smoothly and nicely" -->
  <!-- 2026-12-24 (dictated): "looks severe dull and boding now. Let's get the version feel that and just have it more color accurate … It still needs to be like, you know, joyous to look at, which was the original point of the gradients" -->

- **Dark means black, and black is not everything (native app). The sidebar is black. The pages are filled with silk in the cover's own colours, brightest at the cover, softer and darker away from it, slowly moving. It reaches every edge and never competes with the cover. Never a flat wash of colour, and no grey but the silver of a cover that has no colour.**
  Why: greys and many similar washes look unsure of themselves, and that looks cheap. An app that is black all over looks like nobody is home.
  <!-- 2026-12-24: "i don't like the greys on the app, like the sidebar. i think they should be black-ish … it's not confident enough to present the dark colors as dark … too many washed out gradients … gradients are there to look good, if there's too many of them that look similar, then it just feels cheap" -->
  <!-- 2026-12-24 (dictated, a round later; "route learning" is probably Now Playing): "the app is now too black … literally everything is black now. I wanted the sidebar to be black and maybe I don't know some parts of the app but Not every single thing to just be full black … There should at least be some color, I think, in the background … maybe we can have some sort of gradient on the background and the background is just a moving throughout the app itself. Sort of similar to how it is in the route learning section … so that it is not just pure black background everything" -->
  <!-- 2026-12-24, on black-and-white covers lit in the room's red: "keep it true to the album cover's color. silver gradients are fine in that case." -->
  <!-- 2026-12-24, on lamps of full strength across the whole page: "i feel like the gradients are too strong in color, for eg i really liked the gradient here that we had before compared to now. you can see the older gradient fit the album muchhh better. the new gradient just takes away from the album and app, it's like standing way too much and too strong" -->
  <!-- 2026-12-25 (dictated), on that calmer light when it covered a quarter of the page and the rest was black: "for the gradients they actually are good but I think they're too small … majority of the [screen should] feel like the gradients … the sidebar can stay [black] and … the container in which the main app rests … should [be the gradient] and let the gradient spread throughout that, even if it [fades] out I think [it should] cover the whole thing instead of just like one fourth of the screen" -->

- **The colours behind Now Playing are the cover's core colours, the ones a person would name, each as it is where the cover shows it at its liveliest. Never an average of its shades. A larger colour gets more room. A colour that hardly exists on the cover is left out, and a cover of one colour gives lighter and darker versions of it.**
  Why: a colour that is hardly in the cover throws off the mood of the album, and an average is duller than anything on it.
  <!-- 2026-12-23: "2093 by yeat, the main color is green, but the gradient has a lot of orangey colors … the album covers' dominant colors should be used, and if it doesn't have many then it's fine" -->

- **They are as vivid as the cover, on one smooth scale. A moody cover gives muted, deeper colours and a light, vivid one stays vivid. Moody is less colour, not less light and dark.**
  Why: strong colours behind a dark album feel wrong for the music, and a flat field feels wrong behind any.
  <!-- 2026-12-23: "it should handle moody songs well (because rn they're too vibrant) … on lighter and more vibrant covers it can stay vibrant" -->

- **A colour on screen has the name it has on the cover. A dark yellow may avoid khaki by being lighter or stronger, or by a turn too small to change its name. A grey cover stays grey.**
  Why (*inferred*): khaki is what plain darkening gives, but turning yellow towards gold made olive and green covers orange.

- **The liquid follows the song (native app). It drifts at the song's tempo: a slow song drifts and a fast one visibly moves. On each beat of that tempo the whole field surges onward along its own flow, then eases back, and its light opens a little with it. Nothing else happens on the beat: no rings, drops, flashes, zoom or shaking.**
  Why: the page should belong to the song that is playing. A drop with a ripple was tried, and read as water in a pond and not as music.
  <!-- 2026-12-23: "make the current flow of the gradients according to the tempo of the song" -->
  <!-- 2026-12-24 (dictated; "bond" is a pond): "in the cider app. How they've actually implemented this like pulsing … I don't want an actual water droplet and a bond type of animation. I want the gradient to sort of fulfill with a beat … It should be in a slow to the tempo of the song" -->

- **It pulses as someone nods along: steadily on the song's tempo, never on its sounds. Once the tempo is known every beat pushes, evenly spaced and about equally hard, whether or not something is struck on it, also through fills, breakdowns and held notes. A snare, a hi-hat or a kick beside the beat never pushes. It keeps the speed a head would nod at, neither twice nor half of that, and never changes between them within a song.**
  Why: pushes on single hits were tried. Each one was right and all together had no rhythm. The weight and regularity of the whole kit can give a fast song twice the pulse of a half-time one at the same tempo. The two smaller pushes share the old distance.
  <!-- 2026-12-25 (dictated): "on some songs it is pulsing at half the tempo … it’s pulsing on, almost like, the second kick" -->
  <!-- 2026-12-25 (dictated): "I like how it looks visually … but the tempo, or like when it pulses, is wrong. Right now it's not pulsing on a tempo, it's pulsing on the beat's sounds rather than the beat's rhythm … it's pulsing when a snare hits or when a hi-hat plays, but it's not pulsing in that constant rhythm that the song should. It [should] be more of a tempo based pulse, or how the song feels like it should pulse according to its rhythm, not according to the sounds and when they play." -->

- **The pulse is a restrained, weighted one that is seen at a glance: the liquid gives way like a thicker fluid, each beat carrying it a little further than the drift between beats does, and yielding less per beat in fast songs so the whole never rushes. It looks the same on Apple Music as on a local file.**
  Why: it was once invisible in the app with Apple Music, and then pushed too far and too fast for the beat.
  <!-- 2026-12-24 (dictated): "it's either it's not even pulsing or or it's not even noticeable at times … visible while still looking good … It should sort of look like a restrained pulse." / "i noticed that the pulse is visible and looks decent on the videos you showed, but not in the real app when i play songs in apple music" -->
  <!-- 2026-12-25 (dictated): "The gradient in the Now Playing section: the tempo or the beat moves the gradients quite a lot, so it seems very intense, or the movement is most of the time much more than the beat would make you think right. So let's make the gradients move less, as if they're harder to flow or be pushed around by the beat of the tempo." -->

- **Tempos are looked up online for the song that is on and the two after it, so the pulse starts with the first sound, or soon after (a trial, 26 Dec 2026). Apple says where its songs' beats lie. Where only a tempo is found, the pulse waits until it hears where they lie, and corrects itself by at most 7% of a beat at a time. The speed is settled before the first push and then stays: as Apple counts the song, or for a tempo alone fast if the song is energetic, and otherwise as the listening hears it. A song that an earlier listening found fast stays fast. "Listen only" in Settings, beside "Moving background", goes back to listening alone.**
  Why: waiting to hear the beat took 4 to 18 s on Apple Music. Starting beside the beat on a tempo alone was tried: a fifth of all pushes were beside it, so it waits. Halving every tempo from 142 on was tried too, and put fast rap on every second kick.
  <!-- 2026-12-26: "can't it just find the tempo of the song from a resource online by dynamically searching for it and then pulsing accordingly? this can be prefetched so the pulses feel instant and are consistent. let's try this out, if it feels bad we can revert back to how the pulses are rn." -->

- **Where nothing was found and the tempo is not sure yet, and in music without a steady rhythm, the liquid only drifts, a little faster where it is louder. A song whose beats are known pulses from its first beat, even after reopening the app. Listen ahead to the current and next local files and remember what streams teach us as they play. Corrections are too small to be seen. The pulse is softer in quiet parts, which changes over seconds and never from beat to beat. It is off with Reduce Motion or without "Moving background".**
  Why: waiting to hear several beats wastes the start. Where neither the rhythm nor the tempo is known a pulse is worse than none.
  <!-- 2026-12-25 (dictated): "I want it in less than, let’s say, 400 milliseconds after the song has started … it can prefetch this for the next song" -->

- **Now Playing has players of its own, one for each style. They keep the docked bar's controls, order, labels and keys.**
  Why: the page can look different, but nobody should have to learn the player again.
  <!-- 2026-12-23: "in the now playing page the player can also be styled differently, play around with it" -->

- **Gallery's player is one piece of the app's glass under the cover, exactly as wide as it: the song, its line with the times at both ends, and the controls. Under a large cover the controls share one row; under a small one volume and the tools have a row of their own. Play is a glyph, as on the docked player, never a white disc.**
  Why: loose controls under a cover looked like another app's. With the song outside the glass, the cover, the words and the player read as three things, not two.
  <!-- 2026-12-26: "this player doesn't look like how our new UI does, make it fit the liquid glass and premium look." -->

- **The lyrics are the heart of Gallery's other side: about a third larger or more than they were, with the sung line larger still and the lines around it further back. They grow with the window. Verse still has the largest words.**
  Why: beside a large cover the words were a list at the side.
  <!-- 2026-12-26: "make the lyrics bigger in now playing, to give them more emphasis in the UI there (i'm talking about the Gallery view)." -->

- **The player and everything that floats are liquid glass as on macOS and iOS: the edge bends what is behind it, the middle is calm, and the light along the rim changes around the shape. It must look native, never like a cheap imitation, and stay fast.**
  Why: the plain frosted surfaces were going for that look and did not get there.
  <!-- 2026-12-24: "it should be liquid glass, macos style. it should look extremely good, not cheap liquid glass style. like actualy macos / ios liquid glass, should look almost native. while making it look really good, try to keep it as performant as possible still" -->

- **The player bar comes in several styles, some macOS-like, some common and one of our own, with a switcher in Settings › Appearance (native app).**
  Why: listeners like different players, and all of them keep the same controls, names and keys.
  <!-- 2026-12-24: "make multiple variants of it, some macos style, some common other options, maybe one unique take on the player, etc. have a switcher for this in the settings in appearance" -->

- **The docked player is a little larger, uses the width of a large window, and stands clear of its edges (native app).**
  Why: at full screen it was small and crammed at the bottom, with empty space on both sides.
  <!-- 2026-12-25: "increase it slightly … not that much … make it take up the space, because there is a lot of empty space … Add some more padding between the player and the borders here, so … it's really like a part of the main app's workspace" -->

- **Nothing in a page stands on glass or in a box, album covers included (native app). A tile exists only as a choice, and then it takes the cover's own colour.**
  Why: dark see-through boxes and then liquid glass were tried behind the covers. Both added an edge around every cover, and a page of edges looks tacky. The artist page looked better bare, so now all pages are.
  <!-- 2026-12-26: "i don't really like the new tiles either. they look tacky and ruin the premium feeling the rest of the app has … maybe removing them altogether is fine too … improve how the albums look like in the home page and artists page … their roundings, the typography, spacing / layouting of the text underneath the album … create multiple prototypes for the tiles, have them in the appearance section so i'll make the final choice" -->
  <!-- 2026-12-25: "That was fine when it was all black. But now since it has a background, I think we should give each component a background … it should look good … and should fit overall everything" -->
  <!-- 2026-12-25 (dictated): "The older way without the tiles looked much better in the artist's space. Tiles should basically be only around albums, or similar size things. … Either make it look like the other liquid glass in the app, like real liquid" -->

## Interaction

- **An artist or album name opens its own page, including in the player.** The cover and song title still open Now Playing. Mixed lists line up title, artist, album and time. As the page narrows, the album goes first and the artist moves under the title. On an album, only a different credit needs repeating. A star in the left margin appears on hover or focus and stays for a favourite.
  Why: a name should take the listener where it says, without starting the song or making every row look busy.
  <!-- 2026-12-25: "I want the artist name to be clickable wherever it is … if they click the album name, the album should open." / "I like this favorite icon they have here on hover over the song." -->

- **The menu of Now Playing styles shows a small picture of each in the song's own colours, applies a choice behind it at once, and stays open so that styles can be compared. `V` goes to the next style, `⇧V` to the one before, and Settings › Player has the same choice.**
  Why (*inferred*): a style is chosen by looking at it, so choosing must not close the menu.

- **Level sliders have no knob: the bar is its own handle. It is 6px at rest, 8px on hover and 12px while held, sized with `clip-path` (see `apps/ui/src/components/VolumeControl.tsx`). This applies to the volume control. The seek bar and EQ sliders keep their knobs until the user says otherwise.**
  Why (*inferred*, approved): the user preferred the knobless bar, as in iOS Now Playing.
  <!-- 2026-11-28: "use Live, but make it like Elastic. I love the joyful part on it, and the knob not being there." -->

- **A knobless slider shows its exact value in a label above the end of the fill while held or focused with the keyboard. The label never shows at rest.**
  Why: without a knob, the number is what makes precise adjustment possible.
  <!-- 2026-11-28: "the number from Live would also make Elastic much easier for precise volume control" -->

- **The volume users see is the slider level, not the gain. Always convert it with `volumeLevelToGain()` from `@cadence/protocol` before it reaches an engine, a media element or the phone player. Never write the slider value straight to `.volume`.**
  Why: with a linear mapping, changes near 100% are barely audible. Volume should change the way a person expects.
  <!-- 2026-11-28: "make the volume exponential … so that volume changes when it's closer to 100% don't seem intangible … actually change the volume how a human would expect it to" -->

## Motion

- **The light moves and changes colour on the click.** Start with the cover already on screen, then ease into the new page as its picture arrives.
  Why: waiting for the sleeve to land makes the light feel late.
  <!-- 2026-12-25 (dictated): "The animation should start instantaneously, even though the transition of the gradients itself is slow." -->

- **Changing the Now Playing style or the song moves the covers: the same cover travels to its new place, and can be sent somewhere else on the way. Text and players are set anew with a short fade, never stretched.**
  Why (*inferred*): the cover is what the eye follows. Stretched words look broken.

- **In Shore and Atrium the cover arrives whole and square, as it does everywhere, and melts once it is there. Leaving, it is whole again and travels. Between the two it stays melted.**
  Why (*inferred*): a mask that changes in flight smears, and the eye should follow one object.

- **The lyrics belong to the sound that is heard now. When the sound stops, whatever the reason, the words rest where they are, and go on with it; they are never put right by a visible leap back.**
  <!-- 2026-12-26: "when playback hitches for whatever reason the lyrics don't account for that and continue forward" -->

- **In Deck, a sung line leaves instead of staying above the next. It comes back when the pointer is over the lyrics or the listener scrolls.**
  Why (*inferred*): the song's name stands right above, and the two would crowd each other.

- **Controls dragged with the pointer stretch past their ends with growing resistance (`rubberband()`, 10px cap), then settle back on `--spring-ui` with no bounce. Never a hard stop.**
  Why: the stretch is the joyful part. No bounce because, per `motion.css`, nothing in the app is thrown.
  <!-- 2026-11-28: "I love the joyful part on it" -->

- **Never use `ease-in` in UI CSS. Enforced by `apps/ui/src/__tests__/motion-rules.test.ts`.**
  Why: `ease-in` starts slowly, delaying the moment the user is watching, so the control feels like it's lagging.
  <!-- 2026-11-28: confirmed with "make the fixes" after the animation review flagged ease-in on the volume readout -->
