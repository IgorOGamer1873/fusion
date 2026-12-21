# Working on Fusion

Fusion is Horizon (`upstream`, read only) plus a thin layer, so that Horizon's updates keep merging:

| Part | Where |
|---|---|
| The executable: what is registered and what is left out | `crates/fusion` |
| Name over Horizon's text, own strings, system language | `crates/horizon-client-core/src/fusion_text.rs`, `crates/horizon-client/assets/fusion/lang/` |
| Name in code | `horizon_core::release::NAME` |
| First start (`options.txt` absent) | `fusion_defaults` in `crates/horizon-client-render/src/graphics_preset.rs` |
| Menu colours | `crates/horizon-game/src/look.rs` |
| Loading mark, icons | `crates/horizon-client/src/game/interface/loading_mark.rs`, `crates/fusion/icons/` |
| Built-in mods from horizon-mods (MIT) | `extras/mods/{zoom,fps-overlay,coords-hud,keystrokes}` |
| Cosmetics service kept off | `enabled()` in `game/interface/cosmetics/mod.rs` |
| Names on disk the player sees (settings files, `fusion-mods`, window id) | `tools/fusion-names.py` |
| `fusion-prepare` (Horizon's `horizon-prepare`, renamed in the package) | `tools/fusion-package.sh` |
| FC 0.2: Fabric's registry sync on a server running FC Bridge (only with `FUSION_FC=1`; the content mods come from Igor's Box) | `crates/horizon-client/src/fusion_fc.rs`, two arms in `net.rs` |
| Java bridge (prototype): Fabric client mods translated to WebAssembly (`FUSION_JAVA_MOD`) or on a real Java machine through a Unix socket (`FUSION_JAVA_JVM`), both prepared by Igor's Box; events = HUD frames and item tooltips | `extras/mods/java-bridge` |

Rules:

- Never ship, fetch or ask for Horizon's Microsoft client ID (`docs/forking.md`).
- Register no crate that talks to a Horizon service (heartbeat, official servers, discord, perf-share).
- Don't edit Horizon's lang files: put the string in `assets/fusion/lang/`.
- What the player sees says Fusion; what only the code sees keeps Horizon's name (crates, modules,
  `horizon:` protocol channels, world data under `data/horizon`, `horizon-mod.toml`, prepared
  resources). Worlds, mods and servers stay compatible with Horizon, and its updates keep merging.
- The client tells servers it is `vanilla`, as Horizon does.
- No Minecraft file ever enters the repository.

Build: `cargo build --profile fast -p fusion` to develop, `tools/fusion-build.sh RESOURCES` for the
final one. `tools/fusion-play.sh` starts it with the Minecraft that Igor's Box installed.

## Taking an update of Horizon

```sh
git fetch upstream
git merge upstream/main        # conflicts only where Fusion changed the same lines
python3 tools/fusion-names.py  # gives Fusion's names to what the update added
python3 tools/fusion-names.py --check
cargo check -p fusion
```

A conflict on a file name line: take Horizon's side, then run `fusion-names.py` again.

