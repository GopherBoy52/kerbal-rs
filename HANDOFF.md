# HANDOFF.md — current state

## Stack
- Rust stable, edition 2024, Cargo workspace
- Front end: Bevy 0.20 (`default-features = false`, `3d` only) + bevy_egui 0.43 (egui 0.36) for panels. Physics (planned): Avian or Rapier
- Units: SI internally (cfg mass is tonnes; convert at the boundary). f64 for positions.
- Coordinate system: undecided. Choose in phase 2 and record it here.
- KSP install: `C:\Program Files (x86)\Steam\steamapps\common\Kerbal Space Program` (read-only). Stock + Making History + Breaking Ground (Serenity). **No ModuleManager installed**, so loads use the raw `.cfg` scan.

## Phases
- [x] **1a. Config loading.** `ksp-cfg` parser, `gamedata` catalog, `kerbal` CLI. 3,600 synthetic parts load in about 0.1 s (release build, Linux).
- [x] **1a-verify.** Verified on the real install (Windows, release): 565 parts, 69 ms warm load, 6 parse warnings (all typos in Squad's stock files, not parser bugs), 49 duplicate part names (explained below).
- [ ] **1b. Part browser.** Bevy window: searchable part list. Load a part's `.mu` model and textures only when it's clicked. Split into:
  - [x] **1b-1.** `crates/app` (`kerbal-app`): Bevy + egui window, searchable part list, details panel. No models. Verified launching on the real install: 565 parts listed, duplicates marked ⚠.
  - [x] **1b-2.** Headless `.mu` parser crate (meshes, transforms) from the io_kspblender notes; hand-written fixtures. Split into:
    - [x] **1b-2a.** `crates/mu`: strict reader for every entry type (tree, meshes, renderers, materials v0-3 and v4+, textures, colliders, animation, light, camera, particles). `kerbal model <part | file.mu>`. 17 fixture tests incl. truncation/byte-flip no-panic.
    - [x] **1b-2b.** `kerbal models` sweep. **All 702 `.mu` files on the install parse (68.8 MB, 41 ms parse time, release).** Fixed: v0-2 transforms carry an extra f32 (see below).
  - [ ] **1b-3.** Lazy texture loading (DDS, PNG) on first use.
  - [ ] **1b-4.** Clicking a part loads its model + textures into an orbit-camera view.
- [ ] **2. Orbital sandbox.** Bodies from planet configs, Kepler propagation, time warp, map view.
- [ ] **3. Vessel assembly.** Attach nodes, craft-file load/save.
- [ ] **4. Flight physics.** Rigid parts, joints, thrust, drag, staging.

## Current task
1b-2 is done. **Next: 1b-3, lazy texture loading.** Before starting, run `/codex:review` on phase 1b-2 (`crates/mu`, `crates/cli/src/model.rs`), which CLAUDE.md asks for once per phase.

Plan for 1b-3, a headless loader that does not depend on Bevy:
1. Given a model's folder and a texture name from the `.mu`, find the file. **Names in `.mu` files are not filenames on disk.** The Mk1 pod stores `Mk1_v2.png`, and the OX-4L and LV-T45 store `model000.mbm`, but each folder holds `.dds` files. So match on the name without its extension, in the model's folder, and pick among the extensions found there.
   - Check how often each extension occurs on the install (`.dds`, `.png`, `.mbm`, `.tga`?) before choosing a priority.
   - Normal maps (`kind = 1`, often named `_N`) may need different handling.
2. Decode DDS, in the formats the install actually uses (count them first, e.g. DXT1/DXT5), and PNG. The decoded type should be a plain RGBA or compressed-block struct, so `crates/app` can upload it later.
3. Load only on first use, and cache by path.
4. Add a `kerbal textures` sweep like `kerbal models`: resolve every texture of every model, report misses and per-format counts, and time it.

`mu` format notes: io_object_mu `mu.py` (taniwha), read via its public source, plus the v0-2 transform finding below, which came from the sweep. The reader keeps Unity coordinates (left-handed, Y-up, quaternion `[x,y,z,w]`) and stored triangle winding; axis conversion is the renderer's job (1b-4).

`.mu` files on the install: 702 in all. v0 6, v1 64, v2 31, v3 159, v4 155, v5 287.

CLI commands: `scan`, `search <q>`, `part <name>`, `warnings`, `duplicates`, `model <part | path.mu>`, `models` (sweep every `.mu`; exits 1 on any failure). All accept `--ksp`, `--raw`, `--lang`.
App: `cargo run --release -p kerbal-app` (same `--ksp`, `--raw`, `--lang` flags). Search logic is in `crates/app/src/browse.rs` (pure, unit-tested); `main.rs` is the Bevy/egui shell.

## Duplicate part names (49 on the real install)
From `kerbal duplicates`. Every one has exactly 2 definitions:
- **31** stock parts: the current part in `Squad/Parts/...` and an old copy in `Squad/zDeprecated/Parts/..._v1/` (nose cones, FL-T tanks, docking ports, adapters, etc.).
- **12** Making History structural panels: `SquadExpansion/MakingHistory/Parts/Structural/` and `.../MakingHistory/zDeprecated/Parts/Structural/Panels_v1/`.
- **6** kerbalEVA variants: `Squad/Parts/Prebuilt/` (or MakingHistory for the Vintage suits) and again in `SquadExpansion/Serenity/Parts/Prebuilt/`.

`Catalog::part()` returns the first definition in load order (sorted paths). That happens to pick the non-deprecated part for the 43 `zDeprecated` cases, and the Squad/MakingHistory EVA over the Serenity one.

## Open questions / TODO(verify)
- **Old `.mu` transforms have an extra float (handled; meaning unknown).** In versions 0-2, each transform has one more f32 after its 3 position, 4 rotation and 3 scale floats. Evidence from the sweep:
  - All 101 v0-2 files have it, and none of the 601 v3-5 files do.
  - In all 683 transforms that have it, it equals `scale.x` bit for bit, including non-uniform scales.
  
  It looks like a redundant copy of `scale.x`. It is stored as `Node::legacy_extra` and nothing uses it. The cutoff is `mu::LEGACY_TRANSFORM_BELOW = 3`.
  
  io_object_mu doesn't document it. Its reader only gets through these files because it silently skips unknown tokens, so it steps over this float. `kerbal models` still counts any extra float that differs from `scale.x`. That count is 0 on this install; recheck it with mods installed.
- **`.mu` strings** are decoded as UTF-8, replacing invalid bytes. io_object_mu reads them as Latin-1.
- **Animation curves with type 8** (a bad exporter quirk, handled as io_object_mu does): which wrap value goes where is unverified.
- **A root `CHILD_TRANSFORM_END` token** is accepted and ends the tree. No real file has been seen with one yet.
- **Parts with no MODEL and no `mesh`:** `kerbal model` falls back to the first `.mu` in the part's folder. Unverified that the game does the same. `kerbalEVA` has none of these (EVA kerbals are built differently), so `kerbal model kerbalEVA` reports no model.
- **Which duplicate wins in the real game?** Unknown. For `zDeprecated`, does KSP skip those folders or use load order? For kerbalEVA, the Serenity copy may be meant to replace the base one. Check by watching the real game (e.g. inspect an EVA kerbal's part actions with and without Serenity) before picking a rule. Don't rely on sort order by accident.
- ModuleManager.ConfigCache layout is assumed to be `UrlConfig { parentUrl = ... <NODE> {...} }`. Still unchecked: no MM on this install. Raw scan is the path actually in use.
- Raw mode skips nodes named like `PART:NEEDS[...]` (MM-conditional parts). Harmless without MM.
- The app's summary bar showed **668 ms** load on its first launch, vs 69 ms warm from the CLI. Probably a cold disk cache right after a big release build; unconfirmed. Relaunch and compare before blaming the app.
- Codex review of 1a-verify (P3, not fixed yet): (1) the `duplicates` hint "`kerbal part <name>` shows the first definition" is wrong when a dot/underscore alias (`test.tank` vs `test_tank`) loads first, since `matches_name` treats them as equal; (2) no headless test covers the CLI's `duplicates` title formatting.
- ~~Values containing `{` or `}` would be split.~~ Not seen on the real install: all 6 warnings are typos in Squad's files.

## Log
- Setup: workspace created with 20 passing tests (13 parser, 7 loader, plus 1 ignored real-install test).
- 2026-12-14: 1a verified on the real install (user). Added `Catalog::duplicates()` and `kerbal duplicates`, plus a loader test. 21 tests pass (13 parser, 8 loader), 1 ignored. fmt/clippy clean.
- 2026-12-14: `kerbal duplicates` output reworked: title on the name line, one path per line (long zDeprecated paths overflowed the old 60-char column). A title that differs from the first definition is shown beside its path.
- 2026-12-14: 1b split into 1b-1..1b-4. 1b-1 done: `crates/app` (`kerbal-app`), Bevy 0.20 + bevy_egui 0.43. Searchable, virtualized part list sorted by title (all terms must match name/title/manufacturer), details panel, duplicates marked with all source files. 24 tests pass (13 parser, 8 loader, 3 app), 1 ignored. fmt/clippy clean.
- 2026-12-14: 1b-2 split into 1b-2a and 1b-2b. 1b-2a done: `crates/mu` (strict `.mu` reader, no panics, byte-offset errors) and `crates/cli/src/model.rs` (`kerbal model`). On the real install: Mk1 pod, FL-T400 and OX-4L parse in under 0.1 ms each, with correct trees, materials and texture names. LV-T45 (v1) fails; see open questions. 43 tests pass (13 cfg, 8 loader, 3 app, 2 cli, 17 mu), 1 ignored. fmt/clippy clean.
- 2026-12-14: 1b-2b done.
  - Added `kerbal models` (`model::sweep`, tested against a temp GameData).
  - The first sweep failed on all 101 v0-2 files, every one at the same spot. The cause was an extra f32 per transform that always equals `scale.x`. The reader now reads it for versions below 3.
  - All 702 `.mu` files parse, and the LV-T45 loads with its legacy materials.
  - 45 tests pass (13 cfg, 8 loader, 3 app, 3 cli, 18 mu), 1 ignored. fmt/clippy clean.
