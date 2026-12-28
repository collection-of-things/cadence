# Cadence agent instructions

Before building or changing UI, read [DESIGN.md](DESIGN.md).

Always use `portless` when running an app's development server.

Do not start subagents, commit, or open a PR unless the user asks.

## Verification and engineering rules

- Prefer end-to-end behavior checks over unit tests, and never add a unit test
  that only restates a fix. A check must fail when the behavior breaks and keep
  passing when only internals change.
- Prove work against the real artifact (run the feature and inspect actual
  outputs/evidence), not proxies like "it compiles" or a mock alone.
- Fix root causes at the first wrong decision, not where symptoms surface. Do
  not hide illegitimate states with guards or swallowed errors, and fix the
  pattern everywhere it occurs.
- For non-trivial or repeated checks, extend the verification tools or write a
  small rerunnable script instead of repeating manual steps.

## Skills

For real Electron UI, playback/audio, restart, authenticated Apple Music checks,
or verification-helper changes, read
[verify-cadence](.agents/skills/verify-cadence/SKILL.md). It selects isolated flows,
prerequisites and evidence criteria. Keep the user's app/profile/audio untouched.

For native Rust + Rune UI, parity, playback, restart or Apple Music checks, read
[verify-cadence-native](.agents/skills/verify-cadence-native/SKILL.md) (and
[native/AGENTS.md](native/AGENTS.md)).

For periodic audits of a verification skill and its feature map against source
and the running app, read
[maintain-verification-skill](.agents/skills/maintain-verification-skill/SKILL.md).

For coordinator, persisted-state or adapter event-handling changes, also read
[coordinator-tla-verify](.agents/skills/coordinator-tla-verify/SKILL.md).

When coordinator or persisted-state changes may have drifted from the TLA+ specs
or Rust traces, read
[maintain-formal-verification-skill](.agents/skills/maintain-formal-verification-skill/SKILL.md).

When measuring performance or reporting a speedup, regression, or native-vs-Electron
comparison, read [benchmark-checklist](.agents/skills/benchmark-checklist/SKILL.md).

Before changing shared boundaries where grep misses breakage (`services/audio`,
on-disk files, wire/sidecar protocols, or shared UI crates), read
[blast-radius](.agents/skills/blast-radius/SKILL.md).

When the same mistake or escaped bug repeats, read
[correct](.agents/skills/correct/SKILL.md) to eliminate the class structurally
instead of adding prose rules.
