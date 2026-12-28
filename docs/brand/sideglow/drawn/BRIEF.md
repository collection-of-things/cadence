# The practical page

Your task has the picture and the feeling. This page only has the boring part.

**What it is.** One app icon for Sideglow, a music player for the Mac. The name means a glow that comes from the side. Five artists make one each, all different. Only the drawn icon: no flat logo, no one-colour version, no lettering.

**Look at these first**, in `docs/brand/sideglow/drawn/ref/`: `now-00-first-launch.png` and `now-06-now-playing.png` (the app today), `taken-five.png` (what exists; stay away from these subjects and looks), `kevin-all.png` and `kevin-close.png` (drawn with JavaScript by a model, look at how the marks sit), `loved-1.png`, `loved-2.png`, `bar-hush.png` (pictures the owner loves). Learn from the hand. Do not copy subjects.

**Colours.** Black is `#050506`, and dark means black, never grey or brown. Ember: `#ff2859`, `#ff862c`, `#fff2ce`. Orange gets darker through deep red. You may mix, and you may bring one colour of your own if the picture is better for it. Mix in linear light or Oklab.

**It is an icon.** Most people will only ever see it at 32 to 128 pixels, between Apple Music and Messages.
- Decide the big shape first, flat, at 32 pixels. If it is not already good there, no mark will save it.
- One bright place. A lit edge is a ribbon that swells and thins, at least 30 pixels wide at 1024. Thin lines are gone at 64.
- Fill the tile to all four edges and keep what matters out of the corners; the system rounds them. No frame, bevel, shadow or border.
- The smaller sizes are drawn again with fatter tools and fewer marks, not only shrunk.

**What gives a machine away.** A clean shape with noise on top. An outline with a wobble. Rim light on every edge. Haze, bloom, blur, soft glow, floating dust. The same mark a thousand times. Everything in the middle and symmetrical. A cute face.

**How it is made.** Plain JavaScript on a pixel buffer or 2D canvas, in node: `import { createCanvas, loadImage, ImageData } from '../../kit/canvas.mjs'`. No image generators, no downloaded pictures, no SVG, no fonts, no browser. Seeded randomness. `drawn/research/06-tools.md` says how your medium behaves in real life and how to model it honestly. `pastel/hand.js` is how the hare was drawn: read how it treats paper and pressure, but its look is taken, so build your own.

**Hand in**, in your own folder `docs/brand/sideglow/drawn/<name>/`: your script(s), `large.png` (2048 square), `small.png` (512, used from 128 px down), `tiny.png` (128 or 256, used from 32 px down). Then from `docs/brand/sideglow/`:

```sh
node drawn/look.mjs drawn/<name>                                   # look.png: large, in the Dock, small, beside the others
node drawn/measure/check.mjs drawn/<name>/icon-1024.png --profile loud   # or quiet; a warning light, not a judge
```

**How to work.** Draw, look, redraw. Open your own pictures, whole, close up and tiny, and be a hard teacher. The first one will look like code. Go at least eight rounds, and when a part does not work, throw it out and draw it another way instead of adding to it. Look at the real thing in your head first: how is it built, where does it bend, what does the light do there? Ask what a stranger would call it, and what it looks like by accident. Stop when you would sign it.

Trials go in `/private/var/folders/k3/vdr0wf9168bbnxbsxqtss4g40000gn/T/opencode/sideglow/<name>/`, not in the repo. Touch nothing outside your folder: not the app, its icons, git or servers. Do the work yourself, without agents; four others are working beside you.

**Tell me at the end**, under 150 words: what it is in one sentence, what a stranger would see, what it could be mistaken for, the weakest part, honestly, and what you threw away.
