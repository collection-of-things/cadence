# 09 — What catches the eye, measured

Scripts: `/private/var/folders/k3/vdr0wf9168bbnxbsxqtss4g40000gn/T/opencode/sideglow/swarm/09/` (`lib.mjs`, `measure.mjs`, `dock.mjs`, `check.mjs`). Each icon is shrunk from its alpha tile box to 128/64/32/16 px and measured inside the tile mask. Black = max RGB channel < 0.16; bright = max channel > 0.85; ground = near-black pixels, subject = the rest. dL is Oklab lightness (subject − ground); WCAG is relative-luminance ratio; chroma is Oklab. cx = outline perimeter ÷ disk of equal area (1.0 = disk, higher = busier). detail = share of 32 px lightness variation lost against a 0.5 px blur (lower = cleaner).

## The numbers

At **32 px**:

| icon | black | bright | cover | dL | WCAG | cMean | cPeak | cx | detail |
|---|---|---|---|---|---|---|---|---|---|
| sleeve | .58 | .28 | .42 | .58 | 10.1 | .044 | .222 | 1.02 | .03 |
| caustic | .66 | .11 | .34 | .34 | 4.2 | .055 | .223 | 1.21 | .04 |
| pastel | .62 | .12 | .38 | .38 | 4.6 | .051 | .213 | 2.02 | .06 |
| fold | .52 | .17 | .48 | .37 | 4.2 | .073 | .225 | 1.95 | .06 |
| astra | .70 | .13 | .30 | .40 | 4.5 | .051 | .231 | 1.42 | .06 |
| dock: Cider | .00 | 1.00 | 1.00 | .79 | — | .110 | .237 | .93 | .10 |
| dock: Messages | .00 | .67 | 1.00 | .84 | — | .148 | .227 | .93 | .08 |
| dock: Music | .11 | .79 | .89 | .78 | 15.5 | .000 | .002 | 1.85 | .08 |
| dock: Notes | .00 | 1.00 | 1.00 | .93 | — | .042 | .176 | .93 | .18 |
| dock: Photos | .00 | .83 | 1.00 | .84 | — | .082 | .237 | .93 | .08 |
| dock: Podcasts | .00 | .28 | 1.00 | .58 | — | .179 | .206 | .93 | .08 |
| dock: Raycast | .43 | .01 | .57 | .17 | 2.2 | .027 | .092 | 2.79 | .14 |
| dock: Safari | .00 | .95 | 1.00 | .80 | — | .091 | .238 | 1.00 | .13 |
| dock: Sideglow-instant | .32 | .37 | .68 | .40 | 6.7 | .067 | .237 | 1.87 | .04 |
| dock: TV | .78 | .05 | .22 | .42 | 6.4 | .006 | .107 | 2.90 | .09 |

At 128 px the five barely move (sleeve .60/.30/.40/.62; caustic .66/.12/.34/.35; pastel .64/.15/.36/.41; fold .54/.19/.46/.40; astra .72/.15/.28/.44); 64 and 16 px keep the same ordering. Detail loss at 32 is ≤6% for all five, so 1024 detail does **not** separate them — brightness, chroma and outline do.

**Difference from the Dock.** Ten Dock neighbours average Oklab L 0.675 (a +.016, b 0, chroma .075); the five icons average L 0.24–0.37, ΔE **0.31–0.44** from that mean. Only Raycast (L .33) and TV (L .29) are dark; sleeve is ΔE .036 from Raycast, caustic and astra are .008 apart. So the black tile is the luminance singleton in a bright Dock — but in a dark Dock (Raycast/TV/black wallpaper) that vanishes and the icon must win on its own bright anchor and chroma.

**Findings.**
1. **Sleeve is the only loud one.** Bright .28, dL .58, WCAG 10:1. The other four sit in a middle band — bright .11–.17, dL .34–.40, WCAG 4.2–4.6 — too dim to pop, not deliberately quiet either.
2. **None is a colour singleton.** Mean chroma .044–.073, peak .21–.23, all warm-neutral; Podcasts (.179) and Messages (.148) are twice as chromatic. A loud icon needs one saturated accent.
3. **Busy outlines cost survival.** Pastel (cx 2.02) and fold (1.95) lose the most detail; sleeve (1.02) and caustic (1.21) keep a disk-like silhouette; astra (1.42) is between.
4. **Coverage is healthy** (.30–.48), so size is not the problem; light is.

## Target ranges for a new dark hand-drawn icon

Measured at 32 px (keep 128 within ±10%):

| | **Loud** (must pop in light *and* dark Dock) | **Quiet** (subtle, still found) |
|---|---|---|
| black share | .45–.65 | .55–.70 |
| bright share | .15–.30 | .08–.16 |
| contrast dL | ≥ .55 | .38–.50 |
| WCAG contrast | ≥ 8:1 | 4–6:1 |
| cMean (Oklab) | .075–.12 | .045–.065 |
| cPeak (99th pct) | ≥ .24 | .21–.24 |
| coverage | .30–.50 | .28–.40 |
| outline cx | 1.0–1.6 | 1.0–1.6 |
| detail loss | ≤ .08 | ≤ .07 |
| mean L (tile) | .28–.38 | .24–.32 |

A loud icon needs a bright core over 15–30% of the tile (sleeve's recipe) **plus** one saturated accent (cMean ≥ .08; Ember red `#ff2859` has Oklab chroma ≈ .24). A quiet icon may drop bright share to ~.10 and contrast to ~4.5:1, but needs a single bright point (L90 ≥ .60) and a closed silhouette (cx < 1.6) or it vanishes in a dark Dock beside TV and Raycast (dL .42, WCAG 6.4). Both need chroma above ~.045 or they read grey.

## What vision research says

- **Contrast and feature singletons guide attention.** Wolfe & Horowitz (2017): attention is guided by a small set of attributes — colour, orientation, size, luminance onset, closure — and salience rises with target–distractor difference and distractor homogeneity. A dark tile among bright icons is a luminance singleton; a saturated accent is a colour singleton. https://pmc.ncbi.nlm.nih.gov/articles/PMC9879335/
- **This holds for app icons.** Trapp & Wienrich (2018) varied colour similarity between real app icons: search was highly efficient when the target was easy to discriminate, slower as similarity rose. https://pmc.ncbi.nlm.nih.gov/articles/PMC6191407/
- **Colour singletons capture attention, with caveats.** Capture is strong but reduced by top-down goals and display heterogeneity (Lien et al. 2023, https://journalofcognition.org/articles/10.5334/joc.269). A unique colour still helps in a Dock.
- **Faces and eyes are fast-tracked.** Mares et al. (2016): direct-gaze faces gave shorter express-saccade latencies than averted gaze or buildings; face detection occurs within ~100 ms, triggered by three dark spots (eye sockets, mouth) on a lighter ground. https://pmc.ncbi.nlm.nih.gov/articles/PMC5157993/ — a face-like contrast pattern is a legitimate eye-catcher, though the brief avoids literal faces.
- **Closed silhouettes pop.** Closure is a guiding attribute (Wolfe & Horowitz above; the open-C among closed-O asymmetry, https://pmc.ncbi.nlm.nih.gov/articles/PMC8762685/), matching the cx penalty for pastel and fold.
- **Asymmetry is not automatically salient; symmetry is.** Symmetric displays are detected faster and preferred (Huang et al. 2018, https://pmc.ncbi.nlm.nih.gov/articles/PMC5908848/). An asymmetric icon pops only as a shape/orientation singleton. My inference: use asymmetry for character, not salience; brightness, one saturated accent and a closed outline do the eye-catching.

## Self-check

```
node /private/var/folders/k3/vdr0wf9168bbnxbsxqtss4g40000gn/T/opencode/sideglow/swarm/09/check.mjs <icon.png> --profile loud|quiet
```

Run on the five: sleeve 6/8 (loud), caustic 3/8, pastel 3/8, fold 4/8, astra 2/8 — none currently meets the loud targets, sleeve comes closest.
