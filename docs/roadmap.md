# Four-week roadmap

These are proposed acceptance gates for the first compatibility cases.
The initial workspace establishes the dependency graph and core types.
All parity gates below remain open. Passing a subset covers only the named
cases. Full save, network, gameplay, and visual coverage require further work.

## Week 1 — Local content and reference inputs

Codex defines fixture identities and comparison reports. Pi implements the
manifest, local preparation, and isolated asset decoder tests.

- Verify the release field of the private `vanilla_small_12345.wld` is 329.
  Record its digest and size. Reject a synthetic mismatched release.
- Cover uncompressed and LZX XNB with synthetic Texture2D, SpriteFont, and
  SoundEffect cases. Check exact pixels, glyph metrics, and audio bytes.
  Verify XWB offsets and localization keys against known synthetic values.
- Run preparation twice on the same local input. Require identical manifest
  entries and output digests, zero writes outside the cache, and a clean
  error for each truncated or out-of-bounds sample.

## Week 2 — Save round trips

Codex owns section boundaries and round-trip comparisons. Pi takes separate
record modules and malformed-input tests.

- Compare a no-edit read/write of the private small world and a locally
  created release 329 player file byte for byte. Require zero differences
  and successful reload in the appropriate vanilla server or client.
- Check headers, tiles, chests, signs, NPCs, tile entities, and bestiary with
  at least one nonempty example each. Change one field in a scratch copy,
  reload it, and verify the intended value and unrelated section contents.
- Reject invalid offsets, excessive lengths, and truncation without panics.
  A pass-through blob alone cannot satisfy the edit and reload gate.

## Week 3 — Network and deterministic replay

Codex records a local server session and defines tick checkpoints. Pi implements
assigned message and simulation modules with synthetic tests.

- Exercise IDs 1 through 166 at the framing layer. Split every synthetic
  frame at every byte boundary and concatenate multiple frames. Require
  identical decoded sequences and exact re-encoding. Reject invalid lengths.
- Replay a captured connection and world-entry exchange. Compare message
  order and every decoded field, recording any variable fields in advance.
  Track payload coverage separately from framing coverage.
- Replay a seeded 600-tick case twice with movement, slope contact, a tile
  change, and an inventory action. Require matching state digests at every
  tick. Compare observed positions, tile IDs, and slot changes at the same
  checkpoints against the server trace.

## Week 4 — Behavior and platform integration

Codex integrates style dispatch, rendering, and the shell. Pi implements
individual handlers, HUD views, and touch mappings.

- Exercise at least one NPC `aiStyle`, one projectile `aiStyle`, and one
  item `useStyle`. Match observed event order, spawn ticks, and item counts
  against the reference. Keep a separate coverage count for each registry.
- Run the week 3 replay on desktop and Android arm64. Require identical
  simulation digests with drawing enabled and disabled. Verify equivalent
  touch and desktop actions produce the same tick-stamped commands.
- On both platforms render a synthetic scene with parallax, wall, tile,
  sprite, lighting, and HUD layers. Check sampled pixels against recorded
  expectations with a tolerance of one byte value per channel. On Android,
  confirm Vulkan selection and successful suspend and resume.

## Evidence for every gate

Run the [workspace checks](../AGENTS.md#required-before-finishing) first.
Keep private inputs and reports under the reference fixture directory
(read-only inputs) and `.local/` (generated reports). Record release, build,
platform, fixture digest, seed or command trace, comparison scope, and the
first differing offset, field, pixel, or tick. Missing inputs, unimplemented
paths, and skipped runs leave the gate open. Keep a coverage list for remaining
messages, styles, world generation, liquids, lighting, bosses, and events.
