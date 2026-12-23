# Workspace architecture

The compatibility target is Terraria 1.4.6.2 (`curRelease = 329`). The
workspace currently implements `tr-core`. Other crates define module
boundaries and a few borrowed views or traits. The three binary entry
points exit unsuccessfully with an explanation until implemented.

## Dependency direction

Each arrow points from a consumer to its direct dependencies. The exact
allowlist is in [AGENTS.md](../AGENTS.md). The boundary check reads Cargo
metadata, including dependencies disabled on the current host.

```text
tr-app     -> tr-core, tr-assets, tr-format, tr-protocol, tr-sim, tr-render, tr-ui
tr-prepare -> tr-core, tr-assets
tr-harness -> tr-core, tr-format, tr-protocol, tr-sim

tr-assets, tr-format, tr-protocol, tr-sim, tr-render, tr-ui -> tr-core
tr-core    -> no dependencies
```

`tr-core` is allocation-free. It owns version constants, IDs, errors, vectors,
half-open rectangles, and straight-alpha RGBA colors. Catalog IDs are
zero-based except for `MessageId`, whose raw range is 1 through 166. Use
`get()` for the raw number and `index()` for dense tables. ID storage widths
are independent of file and network field widths. Check signed values and
sentinels before converting. Preserve unknown fields in the originating codec.

## Data flow

1. **Prepare content locally.** `tr-prepare` reads a user-selected `Content/`
   tree. `tr-assets` decodes XNA 4.0 XNB (uncompressed and LZX), XWB, and
   localization JSON from bytes. The CLI writes a versioned manifest and
   prepared data under `.local/`. Builds and tests require no game data.
2. **Load and connect.** `tr-format` owns lossless world and player records.
   Retain section order, raw encodings, and opaque fields alongside decoded
   values so editing one record can leave unrelated bytes intact.
   `tr-protocol` separates incremental TCP framing from message codecs.
   The shell handles files and sockets and converts decoded data into commands.
3. **Step the world.** `tr-sim` advances one deterministic tick from explicit
   state, input, and random streams. Specify iteration order, tie breaking,
   and random draw order in tests. Record tick-indexed events and expose
   read-only snapshots. Rendering cadence must never change the tick sequence.
4. **Present a snapshot.** `tr-app` maps snapshots to UI views and draw data.
   `tr-ui` converts desktop or touch input into intents. `tr-render` owns
   parallax, wall and tile batches, sprite ordering, light maps, and shaders.
   A future wgpu backend will use Vulkan on Android arm64. The desktop binary
   and Android `cdylib` share the shell library.
5. **Verify in isolation.** `tr-harness` replays private fixtures and compares
   externally observable results against a local vanilla server. It can
   exercise codecs and the simulation without a GPU or window system.

## Data-driven behavior

Keep immutable definitions in release-specific tables indexed by typed IDs.
Validate bounds and references on load. Store mutable state on each entity or
item instance. Keep locally derived catalog data in the private cache.

- NPCs and projectiles have separate `aiStyle` registries. A style selects
  a state transition function. Pass the definition, instance state, world
  queries, and random stream explicitly. Record changes in a defined order.
- Item definitions select `useStyle` handlers with parameters for timing,
  targeting, and consumption. The UI submits intent. The simulation validates
  it and emits inventory and combat events.
- Share handlers across IDs. Add a narrowly scoped override only with a
  reproducible case. Report unknown styles with the ID, style, and tick.
  Test each handler with synthetic inputs before adding a differential case.
