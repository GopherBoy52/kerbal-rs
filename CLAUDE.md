# CLAUDE.md — kerbal-rs

## What this is
A from-scratch Rust engine that loads and plays content from the user's own Kerbal Space Program install, the way OpenMW does for Morrowind. Personal use. Goal #1: start up in seconds, not minutes.

You are the architect and UI/visual debugger. Codex (via the `codex` plugin) handles well-scoped implementation, parsing and math tasks, and reviews. `AGENTS.md` holds Codex's copy of these rules. Keep the two files' hard rules in sync.

## Hard rules
1. **Clean room.** Never decompile, open, read, paste or translate KSP's compiled code (`KSP_x64_Data/Managed/*.dll`, especially `Assembly-CSharp.dll`), and never ask Codex to. If a task seems to need KSP's code, stop and ask the user.
2. **The KSP install is read-only.** It is at `C:\Program Files (x86)\Steam\steamapps\common\Kerbal Space Program`. Never write, move or delete anything there.
3. **Never commit KSP files.** No `.cfg`, `.mu`, `.dds`, `.png` or `ModuleManager.ConfigCache` from GameData goes in this repo. Test fixtures are hand-written originals.
4. **Where behavior comes from:** the data files on disk; community format docs (KSP wiki, ModuleManager docs, `.mu` notes from the io_kspblender project); textbook physics (orbital mechanics, rigid bodies); watching the real game run. If you're unsure of a value, say so and mark it `// TODO(verify)`. Don't invent one.
5. **Done means:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` all pass.

## Layout
| Crate | Role | May depend on |
|---|---|---|
| `crates/ksp-cfg` | ConfigNode text parser | nothing |
| `crates/gamedata` | Find GameData, load configs (MM cache or raw scan), part catalog | ksp-cfg |
| `crates/cli` | `kerbal` binary: headless load/search/timing | gamedata |
| `crates/sim` (planned) | Orbits, physics, vessel state. Headless | gamedata, math crates. **Never Bevy or GPU crates** |
| `crates/app` (planned) | Bevy front end | everything |

## Conventions
- **Determinism:** use `Vec`, `BTreeMap` or `IndexMap` for anything iterated in simulation or printed output. `HashMap` is for lookups only.
- **Units:** SI internally (m, kg, s, radians). KSP cfg `mass` is in tonnes; convert at the boundary, not in sim code.
- **Precision:** `f64` for positions and orbits; floating origin in the renderer.
- **Sim timing:** fixed timestep (`FixedUpdate` or a fixed `dt`). No frame-rate-dependent math.
- **Ownership:** handles, indices, or ECS entities. No `Rc<RefCell<T>>`.
- **Windows paths:** never hard-code separators. Store GameData-relative paths with `/`.
- **Loading:** parse text configs up front (fast). Load models and textures lazily, on first use.

## Working with Codex
- `/codex:rescue` only for **scoped** tasks. Write the failing test or an exact spec first, and name the files to touch and the command that proves it's done.
- `/codex:review` once per phase, before merging. Not after every change.
- `/codex:adversarial-review` only for big design calls (orbit propagation, floating origin, part joints, save format).
- Don't enable the plugin's review gate. It doubles quota use on every turn.
- Before `/codex:transfer` or ending a session, update `HANDOFF.md`.

## Session hygiene
One phase or task per session. Read `HANDOFF.md` first; update it last.
