# Terraria Rust

Clean-room pure-Rust reimplementation of **Terraria v1.4.6.2 (`curRelease = 329`)** targeting **Desktop** and **Android arm64 (Vulkan / GLES3 + AAudio)** with a built-in **native cross-platform WebAssembly (`.wasm` + `.trmod`) modding engine**.

- **119,938 lines of pure Rust** across 11 workspace crates
- **Zero copyrighted game assets** in this repository — bring your own legally owned Terraria v1.4.6.2 `Content/` directory
- **1,123 automated tests passing** (925 default zero-external-dep tests + 198 `--features gpu` tests), `clippy --all-targets -- -D warnings` clean
- **100% `#![no_std]` core simulation** (`tr-core`, `tr-sim`) and **`#![forbid(unsafe_code)]`** across all domain crates
- **Android arm64 native modding**: zero-dependency pure-Rust WebAssembly 1.0 interpreter (`tr-mod`) — runs compiled `.wasm` mods natively on mobile without JIT / `.NET` / SELinux W^X issues

---

## Workspace Crates (11)

| Crate | Purpose |
|---|---|
| `crates/tr-core` | `#![no_std]` core IDs (`TileId`, `WallId`, `ItemId`, `NpcId`, `ProjId`, `BuffId`), math (`Vec2`, `IVec2`, `Rect`, `Color`), release-329 constants |
| `crates/tr-assets` | Pure-Rust XNB (`Texture2D`, `SoundEffect`, `SpriteFont`, `DynamicSpriteFont`), LZX decompression, XWB Wave Bank & localization codecs |
| `crates/tr-format` | Lossless Terraria v1.4.6.2 `.wld` (world) and AES-CBC `.plr` (player) binary codecs |
| `crates/tr-protocol` | Release-329 TCP framing, handshake, compressed `TileSection` (Msg 10), and live multiplayer sync (chat, NPCs, projectiles, chests, tile edits, combat text) |
| `crates/tr-sim` | `#![no_std]` deterministic simulation: 19 bosses (Classic/Expert/Master), invasions/moons/Celestial Pillars, Hardmode V-stripe & altars, furniture/pylons/4 vaults, Bestiary/Banners/Journey, town housing, NPC dialogue/economy, wiring, liquids, fishing, mounts/pets, worldgen, 3,603-recipe engine |
| `crates/tr-render` | Headless software compositor, multi-page sprite atlas, lighting & parallax, and feature-gated `wgpu 26` Vulkan/GLES3/Metal/DX12 GPU backend |
| `crates/tr-ui` | Full 1:1 vanilla UI state machines: Title, Character Select/Create, World Select/Create (8 Secret Seeds), WorldGen Progress, Multiplayer, 6-tab Settings, 114 Achievements, Bestiary, Journey Powers, Equipment/3 Loadouts/Housing, Reforge, Rarity Tooltips, HUD, Minimap, Android Dual-Stick Touch |
| `crates/tr-mod` | Zero-dependency, `#![forbid(unsafe_code)]` pure-Rust WebAssembly 1.0 MVP VM, Terraria Mod Host ABI (`tr_mod`), `.trmod` archive & `mod.json` loader, built-in native Wasm mods (`Starlight Arsenal`, `QoL VeinMiner`) |
| `crates/tr-app` | Desktop & Android (`NativeActivity`) application shell, `SpriteFont` & 9-slice UI renderer, 60+ FPS `GpuSceneCompiler`, `cpal` stereo audio, `SaveManager`, live multiplayer client, `ActiveModHost`, and CLI tools |
| `crates/tr-prepare` | Local `Content/` verifier (`--verify-all`) & manifest generator |
| `crates/tr-harness` | Differential parity & regression verification suite (`verify-full-vanilla`, `verify-live-tiles`, `format-roundtrip`, `protocol-probe`) |

---

## Quick Start

### 1. Build & Test (Headless / Default)

```bash
python3 tools/check_boundaries.py
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

### 2. Run Desktop Playable Client (`--features gpu`)

Point `--content` to your own legally owned Terraria v1.4.6.2 `Content/` folder:

```bash
cargo run --release -p tr-app --features gpu -- play \
  --content /path/to/Terraria/Content
```

Connect directly to a vanilla Terraria v1.4.6.2 server:

```bash
cargo run --release -p tr-app --features gpu -- play \
  --content /path/to/Terraria/Content \
  --connect 127.0.0.1:7777
```

### 3. Verify Native Wasm Mods & Full Vanilla Parity

```bash
cargo run --release -p tr-app -- mod-verify
```

### 4. Build Signed Android arm64 Vulkan APK (`--offline-apk`)

Requires `aarch64-linux-android` Rust target, Android SDK (`platform-35`, `build-tools 35.0.0`), and Android NDK r27 (`ANDROID_NDK_HOME`):

```bash
bash tools/build_android.sh --gpu --offline-apk
```

Prebuilt signed APKs are published under **[GitHub Releases](https://github.com/Agonieler/terraria-rust/releases)**.

---

## Android Setup

1. Install `terraria-rust-v0.1.0-arm64.apk` from Releases (`arm64-v8a`, Android 15 16 KB page-aligned, v2 + v3 signed).
2. Copy your own Terraria v1.4.6.2 `Content/` folder to:
   `/sdcard/Android/data/org.terrariarust.app/files/Content/`
3. Place `.trmod` archives or mod folders into:
   `/sdcard/Android/data/org.terrariarust.app/files/Mods/`
   *(Two built-in native Wasm mods — `Starlight Arsenal` and `QoL VeinMiner` — install automatically on first launch and can be managed in **Workshop → Native Mods**.)*

See [docs/MODDING.md](docs/MODDING.md) for creating `.trmod` and `.wasm` mods.
