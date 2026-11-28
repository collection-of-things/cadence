# Cadence design rules

Rules learned from the user's design decisions. Each carries its reason and
the words it came from. Motion implementation details live in
`apps/ui/src/motion.css` (its header lists the house motion rules).

## Principles

- **Cadence follows Apple's interface and motion conventions (macOS / iOS) on every platform, Windows and Linux included. Never adapt the UI to the host OS's look.** The one exception is the window controls: traffic lights on macOS, overlay controls elsewhere, as the shell already does.
  Why: the app should feel Apple-native even on other devices.
  <!-- 2026-11-28: "this app should feel apple native (even on other devices)" -->

## Interaction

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

- **Controls dragged with the pointer stretch past their ends with growing resistance (`rubberband()`, 10px cap), then settle back on `--spring-ui` with no bounce. Never a hard stop.**
  Why: the stretch is the joyful part. No bounce because, per `motion.css`, nothing in the app is thrown.
  <!-- 2026-11-28: "I love the joyful part on it" -->

- **Never use `ease-in` in UI CSS. Enforced by `apps/ui/src/__tests__/motion-rules.test.ts`.**
  Why: `ease-in` starts slowly, delaying the moment the user is watching, so the control feels like it's lagging.
  <!-- 2026-11-28: confirmed with "make the fixes" after the animation review flagged ease-in on the volume readout -->
