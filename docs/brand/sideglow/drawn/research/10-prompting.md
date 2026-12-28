# How Kevin Ngo prompts

## Sources

His full prompt: [x.com/kevin_t_ngo/status/2121303379196662115](https://x.com/kevin_t_ngo/status/2121303379196662115) (13 Nov 2026); drawing: [status/2120722200001122321](https://x.com/kevin_t_ngo/status/2120722200001122321), "JavaScript drawing by Claude Fable 5.2". Text in `drawn/ref/kevin-prompt.txt`, mirrored at [The Prompt Library](https://prompts.fractalaccelerator.com/p/hand-drawn-javascript-masterpiece).

Elsewhere: "I rewatch each video many times and prompt Claude to make small changes until it feels right to me. I also make multiple versions at once and compare all of them." ([24vids](https://www.24vids.com/video/claude-opus-55-drew-every-frame-of-this-animation-in-javascriptthe-whole-p-tw-2103101097204461961)). "I give it room to express itself and draw things it likes to show its personality." ([status/2108276280286425117](https://x.com/kevin_t_ngo/status/2108276280286425117)). His game prompt keeps the bar: "not digital or SVG-like at all." ([PROMPT.md](https://github.com/kevintngo/last-lantern/blob/main/PROMPT.md)).

Others: @Ratchooo tried Kevin's prompt with Fable 5.2 and noted "メタデータ残さないので生成AI画像チェッカーにも引っ掛からない" ("it leaves no metadata, so AI-image checkers don't flag it"; my translation) ([status/2121506658291761298](https://x.com/Ratchooo/status/2121506658291761298)). awesomeslop's north light credits "Kevin Ngo and @Ratchooo" and took: "Name the tools and what each one can't do", "Fix the grain to the paper, not to the stroke", "Forbid blending" ([north light](https://awesomeslop.terrydjony.com/art/009-north-light)).

## What each part does

**The folder.** "Analyze [/Users/kevin/Documents/art] for hands and self-portraits." No style named; he points at his own pictures and names the two things that show a hand.

**The tools.** "choose up to 3 to 5 dry art tools (the best combination), or make up your own tools and colors." Dry: no airbrush, no glow, nothing that blends. "Up to 3 to 5" is loose; "(the best combination)" asks for a considered kit; "or make up your own" makes the model a maker. He never names pastel or crayon.

**The bar.** "It must feel very HUMAN-DRAWN, not digital at all. Not like an SVG." SVG is the default: clean paths, even strokes, flat fills. Naming the failure is the most useful line.

**The practical notes and spelling.** "u can spin up subagents but they all must be the same llm model as u. also try not to use headless chrome browser cuz it hurts my laptops memory." Same model keeps one hand; the laptop note is real. The loose register — "u", "cuz", "smth", "hte", "karoake", "aamazing", "emtions" — reads as a person, not a spec.

**The ask.** "one masterpiece artwork, drawn with Javascript only. 16:9. Very detailed. Put your heart and soul and energy into it." One, not a series. Code only. "Heart and soul" is permission to care.

**The ban.** "It needs to evoke these human emotions, but DO NOT actually have anything from this. dont draw ppl:" — then "again, do not have anything from the story in this art" and "do NOT have any of this stuff in the art pls". Said three times because models drift literal. "dont draw ppl" removes the easiest shortcut and pushes toward place, light, weather, objects. The model must invent a subject that carries the feeling; that is where surprise comes from.

**The first story.** A pitch with no deck, a silent investor, a $1m check, karaoke to "apt by bruno mars and rose" with peach soju, a gold room with a giant X, a laptop, "post it", a hundred comments, a famous retweet, a handshake, In-N-Out double double with fries, "there's no line at all". The details are specific, mundane and a bit embarrassing: "cant spell his name", "the other guy", the burger. They give a precise texture — luck all at once, being seen, warmth, anticlimax — with nothing to copy. The posted pictures: a town packed with small bright kites, warm windows, a sky too big for the frame.

**The second memory.** "ok wait" — visibly unpolished, remembered mid-sentence. N64, Mario 64 face-stretching, Pizza Hut, the driver who drew an elephant on the lid, greasy hands back on the controller. A different feeling: absorption, nostalgia, small care, not wanting to stop. Two unrelated memories make a third feeling neither has alone.

**The style reference with an escape hatch.** "aim for 90s anime look (see oav folder), but not really 90s anime, like something original... i like the colors of whats considered 90s anime tho." He names an era, points at a folder, refuses pastiche, and wants the colours. "mind blowing creative really" is enthusiasm, not a spec.

**The close.** "alright i hope that all made sense, good luck." No checklist, no threats. Trust. **Left open:** subject, tools, composition. **Fixed:** JavaScript only, 16:9, the ban, the feeling, "the colors of 90s anime".

## Where the adaptations stiffen

**The kit is handed over.** `pastel.md` names the paper and all four tools ("Black sugar paper, a bit rough. (1) A soft pastel stick used on its side... (4) A thumb"), allowing "Swap one tool for one you make up if you like." Kevin lets the model choose the kit. `astra.md` is closer — "Pick three to five of your own, real or made up" — but adds "Build the whole icon out of those and nothing else." Kevin never says that.

**The negative becomes a spec.** `pastel.md`: "Write a mark for each: how it starts, drags, skips, runs dry, overlaps... No blur, no smooth gradients, no glow effect, no clean shape with noise on top." Good engineering, but it tells the model how to solve the problem, so it invents less.

**The prompt does the emotional synthesis.** Kevin gives two memories and never says what they add up to. All three adaptations do: `pastel.md` asks for "ordinary dark, and then the light comes in from the side and for a moment everything is lovely"; `astra.md` for "the quiet after something loud, still warm on one side, and the half second before it starts again"; `THREE-PRINTS.md` per commission. This guarantees brand fit, but does the interpreting and collapses two memories into one tidy theme. It is the biggest difference from Kevin, and where surprise is lost.

**The ban becomes a list.** `pastel.md`: "Do not draw: a bus, a street, shops, earbuds, a radio, a door, a hand, a bed, people or faces." `astra.md`: "Do not show: a car, a crowd, a stage, a street, a bed, shoes, people, a record player or a record." `THREE-PRINTS.md` adds "no galaxy, aurora, giant moon, sunset mountain wallpaper or glowing specks." Clearer for compliance, but it turns the ban into a checklist and keeps the literal objects in mind. `THREE-PRINTS.md`'s "Don't draw the metaphor everyone arrives at in the first minute" is the one rule in Kevin's spirit.

**Process and art direction replace trust.** `astra.md` prescribes ideation: "Go through at least twenty of these on paper as plain ideas, throw away the first ten because everybody has those." `THREE-PRINTS.md` prescribes effects: "Find one small way for a hand to disturb the stillness and get an answer, then leave it alone." Good notes, but they crowd the artist's decisions. Kevin gives a feeling and says good luck.

**Subject and composition are narrowed for the icon.** `pastel.md`: "One thing, or one small place, seen close, big in the tile, lit from one side", "simple enough for a stranger to name at 64 pixels", "decide it as a flat silhouette, at 32 pixels, before you make a single nice mark". That is the app-icon brief doing its job; a different task from Kevin's canvas.

**Tone.** Kevin's stories end on a sensation: "there's no line at all", "before washing ur hands cuz u cant wait". The adaptations end more knowingly: "and thats ok, you were there". They are literature; his are a text message. The loose spelling is gone.

## Eight new stories

All eight are new; none reuses a situation from `pastel.md`, `astra.md` or `THREE-PRINTS.md`. Each is for the same instruction as Kevin's: get this feeling into the picture, do not draw anything from it.

1. **The secret of being the only one awake.** (feeling: quiet sovereignty)
"its 1:40am and everyones asleep. ur not supposed to be up. the only light is the streetlamp coming in through the blinds in stripes, and it lands on the corner of ur desk where the old glass of water is. ur playing the same album u always play at this hour, quiet enough that u can hear the fridge click on between songs. u know the exact second the third track starts because the singer takes a breath. u mouth all the words. u dont move. the stripes on the wall move a little when a car goes past, then stop. u stay for one more song."

2. **The silence after the last song.** (feeling: the room still full)
"the last song finishes and the room is suddenly so quiet u can hear ur own ears. the lamp on the left side of the desk is the only thing on, and it makes a small warm oval on the wall behind the speaker. the speaker clicks off. u sit there. u dont reach for ur phone. the pipes tick. outside, a fox or something goes through the bins and u dont even look. u feel like the song left something in the room and if u move too fast it'll go. after a while u notice ur tea has gone cold and u drink it anyway."

3. **A song from a passing car.** (feeling: almost catching someone else's song)
"a car goes past outside with its windows down and for about two seconds u hear their song. its loud and tinny and u only get the chorus. then its gone. the headlights come in from the left and slide across the ceiling and down the wall and disappear. u sit up. u try to remember how it went. u hum it once, wrong. u hum it again. u get one bit right and then lose the rest. u think about opening the window but its cold. then u put ur own music back on and it sounds nothing like it."

4. **The song that puts you back in a year.** (feeling: involuntary memory)
"u put on a playlist u made years ago and forgot about. track six starts and u know it in ur body before u know it in ur head. its the song u played on repeat the winter u had the bad haircut and the broken phone. u can see the exact corner, the exact grey sky, the exact hoodie. the only light in the room is the little clip lamp on the shelf, pointing down at the floor, and it makes the carpet look yellow. u sing the second verse wrong on purpose, the way u used to. when it ends u skip back and play it again."

5. **The bad song you love.** (feeling: unashamed joy)
"its late and ur playing the worst song ever made. u know its bad. u dont care. the light from the kitchen is coming in through the doorway in one long rectangle across the floor, and ur dancing in it, badly, in socks. u sing the chorus in a voice u would never use in front of anyone. u do the little arm thing. u almost knock over the chair. the song is three minutes long and u play it twice. the second time u do the arm thing better. u are just a person in a rectangle of light being stupid on purpose."

6. **The happy song that makes you sad.** (feeling: sweet melancholy)
"the song is happy. its so happy. theres a tambourine and everything. and ur sitting on the floor with ur back against the radiator and the streetlight is coming in from the side and making a long shape on the carpet, and u feel absolutely terrible. not in a bad way. in a way thats almost nice. u think about the people who were in the room when this song was recorded, all of them probably dead or old now, and how they thought they were making something that would make people happy. it does. u let it. u dont skip it."

7. **The song cuts out.** (feeling: being dropped back into the room)
"the song is right at the good bit and then it stops. not fades. stops. the little speaker on the shelf blinks blue and the room is suddenly just a room. the light from the window is still coming in from the left, still making that shape on the wall, but now u can hear the clock and the tap dripping and someone's telly downstairs. u pick up ur phone. no signal. u put it down. u notice a crack u never noticed before, going from the light fitting to the corner. after maybe a minute the song comes back on, a few seconds further along, like nothing happened."

8. **The end of the album.** (feeling: sated stillness)
"the album ends and u dont put anything else on. the last track has that long quiet bit at the end and u let it run all the way out. the lamp is on the left of the bed, low, making the pillow next to u look gold. the rest of the room is dark. u feel full, like after a big meal, like u couldnt fit another song in even if u tried. u think about what u have to do tomorrow and it doesnt seem so bad from here. u turn the lamp off. the last bit of light is the streetlamp through the curtains, thin and orange."
