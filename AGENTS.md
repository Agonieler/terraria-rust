# Parallel work rules

Target Terraria 1.4.6.2, release 329, on desktop and Android arm64. Read
[the architecture](docs/architecture.md) and agree on the observable result
and test case before dividing a change.

## Ownership

Codex (gpt-6.3-astra) owns architecture, complex algorithms, integration,
and differential verification. Pi (deepseek-v4.1-flash) owns modular
implementation and focused tests within the assigned paths.

| Primary owner | Paths | Scope |
| --- | --- | --- |
| Codex | Root files, `tools/`, `docs/`, all Cargo manifests and the lockfile | Dependency graph, shared contracts, integration checks |
| Codex | `tr-core`, `tr-harness`, `tr-app` | Public primitives, reference comparisons, platform wiring |
| Codex | `tr-format`, `tr-protocol`, `tr-sim`, `tr-render` | Codec layouts, tick order, algorithms, rendering interfaces |
| Pi | `tr-assets`, `tr-prepare`, `tr-ui` | Decoders, local cache, presentation and input, unit tests |

- Claim exact files and the test scope in the task handoff. Each file has
  one writer at a time. The primary owner can delegate a whole module and
  its tests, such as `tr-sim/src/recipes.rs`, to another worker.
- The crate owner integrates `lib.rs`, public API changes, and module
  registrations. Agree on signatures and error cases before concurrent
  implementation. Keep tests beside the module or in a uniquely named test file.
- Work in separate worktrees when available. Keep diffs scoped to the claim.
  Do not reformat, reset, stage, or revert another worker's changes. Coordinate
  overlapping edits with the owner before touching the file.
- Hand off changed paths, contract changes, commands and results, remaining
  gaps, and reproduction details for any differential failure.

## Dependency policy

The following are the only allowed direct dependencies. This also
covers optional, target-specific, build, and dev dependencies.

| Crate under `crates/` | Permitted direct dependencies |
| --- | --- |
| `tr-core` | None |
| `tr-assets`, `tr-format`, `tr-protocol`, `tr-sim`, `tr-ui` | `tr-core` only |
| `tr-render` | `tr-core`, optional `wgpu` under `gpu` |
| `tr-app` | `tr-core`, `tr-assets`, `tr-format`, `tr-protocol`, `tr-sim`, `tr-render`, `tr-ui`. Optional under `gpu` are `wgpu`, `winit`, `pollster`, `cpal` and Android-only `android-activity` |
| `tr-prepare` | `tr-core`, `tr-assets` |
| `tr-harness` | `tr-core`, `tr-format`, `tr-protocol`, `tr-sim` |

- Keep `tr-core` and `tr-sim` `no_std` and free of third-party dependencies.
  Pass time steps, commands, data, and random state explicitly. Never add
  rendering, windowing, networking, filesystem, or OS calls to simulation.
- Put adapters in the consuming application or tool. Keep the graph acyclic.
  The architecture owner reviews new dependencies and updates manifests,
  `Cargo.lock`, this table, and `tools/check_boundaries.py` together as needed.
  Default builds must resolve only workspace crates. Enable `tr-render/gpu`
  from `tr-app/gpu`. Only the exported Android `android_main` function may
  allow the Rust 2024 unsafe attribute for `no_mangle`.

## Clean-room boundary

- Use independent Rust implementations, public format information, and
  black-box observations from a legally owned local installation. Never
  consult, translate, copy, or commit decompiled C#.
- Treat `/home/antigravity/terraria_ref/1.4.6.2/data/noarch/game` as
  read-only. It contains `Content/` and the local `TerrariaServer` reference.
  Read private goldens from `/home/antigravity/terraria_ref/fixtures/`.
- Never copy copyrighted assets into the source tree, embed them, commit them,
  or distribute them. Only user-initiated local preparation may write derived
  content to ignored `.local/`. Keep saves, traces, and server output private.
  Use a scratch directory for server runs and round trips.
- Commit only original synthetic fixtures and tests that work without an
  installation. Do not read reference paths from build scripts or default
  tests. Review untracked files and staged changes before committing.

## Required before finishing

Run these from the workspace root. Fix failures and warnings. Report any
blocked check explicitly. A skipped reference run cannot establish parity.

```sh
cargo fmt --all -- --check
python3 tools/check_boundaries.py
cargo check --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

For platform changes also run `cargo check -p tr-app --lib --target aarch64-linux-android`.
For GPU changes test both `tr-render` and `tr-app` with `--features gpu`, run
Clippy on both with that feature and repeat the Android check with it enabled.
For parity claims include the release, fixture identity, input or seed, and
comparison result per [the roadmap](docs/roadmap.md).
