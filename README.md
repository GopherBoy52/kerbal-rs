# kerbal-rs

A from-scratch Rust engine that loads content from your own KSP install. Personal project. Rules for AI agents are in `CLAUDE.md` / `AGENTS.md`; current state is in `HANDOFF.md`.

## Setup on Windows
1. Install Rust with **rustup** from rust-lang.org. When asked, install the Visual Studio C++ Build Tools (MSVC); Rust needs its linker.
2. Put this folder somewhere outside `Program Files`, e.g. `C:\dev\kerbal-rs`.
3. Optional, makes builds much faster: add `C:\dev\kerbal-rs\target` to Windows Security → Virus & threat protection → Exclusions.
4. Run:
   ```
   cd C:\dev\kerbal-rs
   cargo test --workspace
   cargo run --release -p kerbal-cli -- scan
   ```
   With no `--ksp`, the CLI uses `KSP_ROOT` and then the default Steam path.

Always time loads with `--release`. Debug builds are much slower.

## Commands
```
kerbal scan                  load everything, print counts and timing
kerbal --raw scan            ignore ModuleManager's cache, parse every .cfg
kerbal search <text>         find parts by name or title
kerbal part <name>           details for one part (mk1pod_v2 or mk1pod.v2 both work)
kerbal warnings              list malformed-config warnings
```

## AI tooling
- Claude Code: run `claude` in this folder. It reads `CLAUDE.md`.
- Codex plugin, inside Claude Code: `/plugin marketplace add openai/codex-plugin-cc`, `/plugin install codex@openai-codex`, `/reload-plugins`, `/codex:setup`. Codex reads `AGENTS.md`.
- Make sure `ANTHROPIC_API_KEY` is not set, so Claude Code uses your Pro plan.
