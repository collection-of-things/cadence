# The Sideglow logo: shared brief

Five artists each make one logo, each with an idea of their own. This page is for all of them. Your own task gives you your tools, your territory and your feeling.

## What we are making

Cadence, a music player for the Mac, has been rebuilt as a native app and is now called **Sideglow**. It needs a logo that belongs to the app as it looks today. The name is the brief: a glow that comes from the side. It is also the side of a record.

The logo is one idea in three forms: the **app icon**, the small **mark** beside the name in the sidebar, and a **one-colour** version for the menu bar. The icon can be a rich picture. The mark and the one-colour version must be the same idea said in a few flat shapes, not a shrunken picture.

## Look at these first (open every image)

In `/Users/xdd/.t3/worktrees/cadence/t3-liquid-glass-63df40b0a5e5068f/docs/brand/sideglow/kit/ref/`:

- `app-home.png`, `app-listen-now.png`: the app now. A black frame, and behind the page a large piece of dark silk lit from one side.
- `app-pages-in-four-colours.png`: the same pages lit by four covers. In each pair the lower row is how it is now.
- `app-now-playing.png`: folded glass that flows behind the playing song.
- `current-icon.png`: the logo you are replacing.
- `dock-neighbours.png`: what it will stand between.

Then read the section "Sideglow experiment" in `/Users/xdd/.t3/worktrees/cadence/t3-liquid-glass-63df40b0a5e5068f/DESIGN.md`. It says how the app thinks about light. It says that three offset discs are the icon: that line is what we are replacing.

## The look it has to fit

- **Black is the ground.** The app's black is `#050506`. Dark means black, never grey, navy or charcoal.
- **Light comes from one side and falls on something.** A few edges are bright, some crisp and some out of focus, and the rest sinks away. It is never a halo around a shape and never rings. The user threw out blobs, washes and even, middling tones as cheap, and wants real light, real dark, and joy.
- **Colours stay clean as they get darker.** Orange ends in a deep red, not in brown. Nothing passes through grey. Mix in Oklab or linear light, not in plain sRGB, and add a little fine grain so nothing bands.
- **Three rooms.** The listener picks the app's light. Ember is the default and the one to design in: `#ff2859`, `#ff862c`, paper `#fff2ce`. Stereo is `#5e4aff`, `#5fa1ff`, `#cdf6ff`. Grove is `#00957e`, `#6dde93`, `#f9fcac`. The mark takes the room's three colours. The icon may, if your idea allows it.
- **Paper** (`#fff2ce`) is the one pale solid thing in the app, the Play button. It is good for the one place where the eye should land.

## Why the current one goes

Three flat discs on top of each other. They look like stickers in an app that is deep and lit. Nothing in it is actually lit from the side. In one colour it is a blob. It reminds people of a bank card. Do not tidy it up or bring it back in another form.

## What a logo has to do

- **One idea you can say in one sentence**, and nothing in the picture that the sentence does not need.
- **A silhouette of its own.** Somebody who saw it for five seconds should be able to draw it from memory. Squint, or look at it at 32 pixels: is it still this and nothing else?
- **It holds next to its neighbours.** Others in the Dock are flat, bright and simple. Ours may be the dark one with a real light in it, but it must not be the murky one. Something in it has to be bright.
- **It survives 16 pixels and one colour.** Draw the small sizes for themselves: fewer parts, thicker parts, more light. You are told the pixel size, so use it.
- Not allowed, because everybody has them: play triangles, notes, headphones, equaliser bars, sound waves, microphones, a plain grooved record, an orb, a gradient blob, a sunset over a line, a bare letter on a gradient. Nothing that could be mistaken for Apple Music, Spotify, Tidal, Podcasts or Mastercard.
- No bevel, glossy border or drop shadow around the tile. macOS adds its own edge.

## What to hand in

Work only in your own folder `docs/brand/sideglow/<name>/` in that worktree. The heart of it is `logo.js`, a plain ES module that draws on a 2D canvas, with no libraries. The script *is* the art. No image generators, no downloaded pictures, no SVG files.

```js
export const name = 'Name of the concept';
export const rooms = true;               // false if the icon exists in Ember only
export async function load(env) {}       // optional: env.createCanvas(w, h), env.loadImage('file beside logo.js')
export function tile(ctx, S, o) {}       // the app icon, S×S, filled to all four edges; the kit cuts the corners
export function mark(ctx, S, o) {}       // the mark on nothing, S×S, flat, about 29 points wide in the app
export function mono(ctx, S, o) {}       // the mark in one colour, o.ink, on nothing; the menu bar's 16 and 32 pixels
// o.light = the room's three colours, o.ground = '#050506', o.room, and o.px = how many pixels the whole icon has
```

If the icon takes longer than about 3 seconds to draw, let your script draw it once at 1024 or 2048 and save it as a PNG or WebP in your folder, keep that script there too, and let `tile` scale the picture. Use seeded randomness, so that it is the same each time.

Look at it with the kit, from `docs/brand/sideglow/`:

```sh
node kit/proof.mjs <name> --quick   # <name>/out/tile-1024.png and out/small.png
node kit/proof.mjs <name>           # <name>/proof.png: icon, Dock, small sizes, rooms, one colour, in the app
```

`kit/canvas.mjs` exports `createCanvas`, `loadImage` and `Path2D` for your own trial sheets.

## How to work

- **Draw, look, redraw.** Open your own pictures with your image reader, whole, cropped at full size, and small. Be a hard teacher. Your first version will look like code. Expect at least six rounds. When a passage does not work, throw it out and find another way; do not pile effects on it.
- Before you settle on a form, put at least eight really different versions of your idea on one sheet as plain shapes, at 200 and at 24 pixels, and choose with your eyes. An idea that only works large is not a logo.
- Then ask of the finished one: What does a stranger say it is? What does it look like by accident (a face, a body part, food, somebody else's logo)? Which part is weakest? Fix that, then look again.
- Judge it on the full proof sheet, in the Dock and beside the name. That is where it lives.
- Put trials in `/private/tmp/sideglow-logo/<name>/`, not in the repo. Leave only `logo.js`, a script and picture it needs, `out/` and `proof.png` in your folder.
- Do not touch anything else in the repo, the app's own icons, git, servers, or the running app. Do not open a browser. Do not spawn agents. Others work beside you.

## Report back, in under 200 words, plain English

The idea in one sentence. What a stranger would see. How it is drawn, in a sentence or two. How it does at 32 and 16 pixels and in one colour. What it could be mistaken for. The weakest part, honestly. What you tried and threw away. The path of `proof.png`.
