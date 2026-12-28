# 06 — Tools and marks

**What `pastel/hand.js` does well.** An honest model of one family: a dry stick on tooth. `sheet()` builds a rank-normalised height field from three blurred noise scales plus hairs, so pressure `p` touches exactly the share `p` of the paper. `pull()` treats the stroke as an object: chipped stick face, runs along the pull, clumps, taper, tremor, dry-out; `wax` and `full` give resist and saturation. `thumb()` carries and redeposits pigment with skin ridges; `crumbs()` drops dust; `lift()` downsamples in linear light.

**What it cannot do.** No stack of films with thickness where a tool removes the top (scratchboard, sgraffito, mezzotint, lino); no transfer from a plate (prints, monotype); no shading from the gradient of `h`, so no sheen or metal; no bristle bundles; no per-layer registration; no fibres as objects. Its pigment is one opaque-ish "over" alpha, with no transparent glaze versus opaque cover. Those need different models, not more parameters on `pull`.

## Ten media, honestly modelled

**1. Scraperboard.** Black India ink on white kaolin clay ([judylavoieart.com](https://judylavoieart.com/beginners-guide-to-scratchboards/)). A knife cuts ink and clay; the white is clay, not paint. A mark starts as a nick, drags as a V-groove with a bright core and a ragged ink lip, skips where the blade rides a pit. It never runs dry. Cutting back over ink removes earlier work. Tell: chalky warm white, a dark lip at the groove edge, taper and wobble. Model: stack `[inkThickness, clay]`; scratch subtracts thickness along the path with a blade-width profile; reveal clay where thickness ≤ 0; push an ink ridge to the shoulders.

**2. Sgraffito through oil pastel.** Wax colour, then black wax on top; a tool scrapes the top wax and reveals colour ([explore-oil-pastels-with-robert-sloan.com](http://explore-oil-pastels-with-robert-sloan.com/sgraffito.html)). Wax is smeary: the cut pushes a ridge to its sides and drags colour into the scratch. Starts with a blob where the tool lands, clogs and skips, never dries. Overlap: a second scratch reaches paper. Tell: crumbly edges, colour contamination, shiny ridges. Model: two wax layers with thickness; scratch removes the top layer; displaced wax goes to the shoulders.

**3. Mezzotint.** A toothed rocker raises burr over copper; ink held in burr prints black. A scraper flattens burr for light, a burnisher polishes for near-white ([metmuseum.org](https://metmuseum.org/essays/the-printed-image-in-the-west-mezzotint)). The mark is a *reduction of a field*, not a line: soft swaths, cumulative passes, dark specks where burr survives. Tell: velvety black, grainy lights, no hatching. Model: burr field `b`; ink density = `b`; scraper lowers `b` by pressure × falloff; burnisher pushes to 0.

**4. White-line woodcut.** One block, V-gouge grooves between colour areas, each area brushed with a different colour and printed by hand; the groove prints as a paper-white line ([ifpda.org](https://ifpda.org/glossary_term/3307)). Tell: white lines are paper, slightly ragged; colour shows brush direction and wood grain; shallow grooves bleed. Model: colour field + groove mask; groove reveals paper tooth; colour modulated by 1-D grain noise and brush streaks.

**5. Reduction linocut.** Carve, ink with brayer, print; carve more, print the next colour over it ([ritualispress.com](https://ritualispress.com/pages/glossary/reduction-printing)). Ink is opaque and flat, fills tooth, edges crisp with slight squeeze; misregistration leaves earlier colour as a fringe on one side and a paper gap on the other. Tell: flat colour, brayer mottle, offset layers. Model: one carved mask per colour, opaque composite, per-layer affine offset, half-pixel edge dilate.

**6. Monotype wiped with a rag.** Rolled ink film on a plate; a rag removes ink; paper takes what remains ([bgprintmakers.org](https://bgprintmakers.org/article/subtractive-monotype-drawing-by-removing-ink-from-a-plate-10357)). Wipe starts soft, drags in streaks along rag folds, skips when dry, redeposits when loaded. Overlap: wiping twice lightens; a dirty rag darkens. Tell: feathered lights, directional streaks, roller mottle, no carved edge. Model: film thickness `t`; rag carry buffer; remove with soft falloff and streak noise; redeposit where carry is high; transfer = `t` × contact.

**7. Chalk on slate.** Calcium carbonate breaks into particles that lodge in slate's pores ([blogs.ubc.ca](https://blogs.ubc.ca/etec540sept13/2013/10/27/the-rise-of-the-classroom-blackboard)). Starts light, builds with pressure, skips on smooth patches; opaque, dusty, smudges and erases to a ghost. Tell: fuzzy edge, slate through thin chalk, dust halo. Model: tooth field; deposit on peaks with soft threshold; smudge = carry buffer; eraser removes partially.

**8. Gold leaf.** A metal film laid on size and bole; it tears, wrinkles, overlaps and cracks; agate burnishing makes it mirror-smooth ([atelier-st-andre.net](https://atelier-st-andre.net/en/pages/technique/icon_technique/bole.html)). It does not drag or run dry. Overlap: a second leaf covers the seam, leaving a faint double edge. Tell: specular that moves with the light, sharp crinkles and cracks, warm reflected colour, dark where it misses the light. Model: coverage mask with torn edges; normal from crinkle height; gold F0 × specular/fresnel + amber diffuse; burnish lowers roughness.

**9. Drybrush ink or gouache.** A stiff brush with little opaque paint touches only tooth peaks ([arttechniques.com](https://arttechniques.com/techniques/dry-brush)). Starts with a blob, breaks into parallel bristle streaks, skips as pressure drops, runs dry into separated lines; a second pass fills the gaps and kills the texture. Tell: broken streaks, paint on peaks only, ragged ends. Model: bristles with load and offset; each deposits on peaks above a threshold; load decays and splits along the stroke.

**10. Coloured pencil on black.** Transparent waxy layers on tooth; a white underlayer is needed for brightness ([finearttutorials.com](https://finearttutorials.com/guide/drawing-on-black-paper)). Builds with pressure, skips in valleys, glazes over and stops accepting pigment; black kills transparent colour. Overlap: layers mix optically; burnishing fills the tooth. Tell: visible tooth, hatching, paper showing through. Model: pigment layers, alpha = tooth × pressure, composite over black, track saturation.

## Six sets

**1. Scraperboard night.** Knife, broad scraper, fibre pad, white ink, chalk dust. Subject: night hill with sheep, grass, fur, a lit window — anything where white line *is* the light. At 32 px fine scratches average to grey; keep 3–4 strokes ≥ 1.5 px and one solid white shape.

**2. Gold leaf on black gesso.** Gesso, size, leaf, agate burnisher, crackle. Subject: one small metal thing catching side light — a bell, a key, a moth wing, a record rim. At 32 px gold becomes a yellow blob; it needs a black surround, one hard white specular and one dark reflection.

**3. Mezzotint.** Rocker, scraper, burnisher, ink, paper. Subject: soft velvet light — a silk fold, a sleeping animal, a feather. At 32 px grain and gradients turn to grey mush; use two values and a strong silhouette.

**4. Reduction linocut, misregistered.** Lino, gouge, brayer, 2–3 opaque inks, registration pins. Subject: bold graphic — a hand, chair, lamp, stack of records. At 32 px fringes become colour noise; offset must be ≥ 2 px at 32 and shapes big.

**5. White-line woodcut.** Wood, V-gouge, brush, gouache, grain. Subject: still life with separate colour areas — bowl, bird, lit window. At 32 px white lines close up; use 3–4 big areas and one thick white line.

**6. Monotype rag wipe.** Rolled ink, rag, cotton bud, press. Subject: atmospheric light — trees, rain on glass, a figure in a doorway. At 32 px streaks and soft edges blur away; keep one bright shape with a firm edge.

*NPR grounding:* paper as a height field and pigment on peaks ([Curtis et al. 1997](https://www.cs.princeton.edu/courses/archive/fall00/cs597b/papers/curtis97.pdf); [Kalnins et al. 2002](https://cs.brown.edu/people/jhughes/papers/Kalnins-WND-2002/paper.pdf)), pencil models ([Sousa & Buchanan 2000](https://ires.cpsc.ucalgary.ca/publ/papers/2000/refs/Costa%20Sousa%20%26%20Buchanan%20'00.pdf)), wax deposition and carving ([Rudolf et al. 2004](https://people.scs.carleton.ca/~mould/papers/crayon-cgf.pdf)).
