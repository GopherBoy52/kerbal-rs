# AGENTS.md — kerbal-rs (Codex)

## What this is
A from-scratch Rust engine that loads and plays content from the user's own Kerbal Space Program install (like OpenMW for Morrowind). Personal use. Goal #1: start up in seconds.

You usually get tasks from Claude Code through the `codex` plugin (`/codex:rescue`, `/codex:review`, `/codex:adversarial-review`, `/codex:transfer`). `CLAUDE.md` is the architect's copy of these rules. The hard rules below are the same in both files.

## Hard rules
1. **Clean room.** Never decompile, open, read, paste or translate KSP's compiled code (`KSP_x64_Data/Managed/*.dll`, especially `Assembly-CSharp.dll`). If a task seems to need it, stop and say so.
2. **The KSP install is read-only.** It is at `C:\Program Files (x86)\Steam\steamapps\common\Kerbal Space Program`. Never write, move or delete anything there.
3. **Never commit KSP files.** No `.cfg`, `.mu`, `.dds`, `.png` or `ModuleManager.ConfigCache` from GameData in this repo. Fixtures are hand-written originals.
4. **Where behavior comes from:** data files on disk, community format docs, textbook physics, watching the real game. If unsure of a value, mark it `// TODO(verify)` and say so in your summary. Don't invent constants.
5. **Done means:** `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` all pass. Report the actual output, not "should pass".

## How to work
- Stay inside the files and scope you were given. If the task needs a wider change, stop and describe it instead of doing it.
- Every new behavior gets a test that runs without a window or GPU.
- `crates/sim` must never depend on Bevy or any GPU crate.
- SI units internally; cfg `mass` is tonnes, so convert at the boundary. `f64` for positions and orbits.
- Handles, indices or ECS entities over `Rc<RefCell<T>>` and self-referential structs.

## Review checklist (`/codex:review`, `/codex:adversarial-review`)
- `HashMap`/`HashSet` iteration order leaking into sim state or output
- f32 where f64 is needed; precision loss far from the origin
- Frame-rate-dependent math, or system-ordering assumptions in the game loop
- Parsers that panic on malformed mod files instead of warning
- Silent truncation (`as` casts), Windows path handling, BOM/CRLF input
- Anything that writes to the KSP install, or copies KSP files into the repo
- Ownership choices that would block lazy asset loading later

## Handoff
Before finishing a task or a transferred session, append to `HANDOFF.md`:
- files changed and tests added
- open questions and `TODO(verify)` items
- the next recommended task
