# External runtime research and integration plan

## Direction

The target is a native macOS host for an Xbox Series guest: no Windows host,
Wine, CrossOver, or virtual machine. The Mac host owns memory, scheduling,
windowing, audio, input, and Metal presentation. Xbox executable formats,
guest x86-64 state, and guest ABI rules remain guest compatibility interfaces.

The external repositories are implementation references and reusable
open-source components where their licenses and architecture fit. They are
not sources of game executables, game assets, shader dumps, or proprietary
title data. Do not add any such material to this repository.

## Reference repositories

The pinned submodules are:

| Repository | Pinned revision | Useful areas | Intended use |
|---|---|---|---|
| ProjectLeonida/Mandy-MacOS | b807b205cf42957906d75376bb89fc87355d957f | `host/src/main.cpp`, `host/src/win/appkit_window.h`, `host/src/win/appkit_window.mm`, `d3d12_metal/src/metal_present.cpp`, `tools/play.sh`, `packaging/play_launcher.sh`, `d3d12_metal/tools/build_play.sh` | Primary native-macOS architecture reference: host lifecycle, AppKit window, Metal presentation, launch preflight, packaging, and runtime safety. |
| ProjectLeonida/mandy | 99a29d10ee734520c9cf1d164138b605ff636ec5 | `d3d12/crates/leonida-loader`, `leonida-pe`, `leonida-hle`, `leonida-gpu`, `leonida-shader`, `launcher/native/src/commands.rs` | Compare loader/HLE/GPU/shader boundaries and launcher command modelling. Its native launcher currently targets Windows/Linux, so it is not a macOS host implementation. |
| zsy-miao/G6Recomp | 82ccaa5d4b3fdc1edb9cdd95c8dbab4ee7cde352 | `app/g6recomp/src/main.cpp`, `app/g6recomp/src/runner.cpp`, `tools/x64recomp`, `tools/shaderrecomp`, `tools/rpfscan` | Recompiler and analysis-tool architecture reference. It is not a source of GTA game files and is not a drop-in native macOS runtime. |

All three referenced repositories are GPL-3.0 projects at the pinned
revisions. Preserve their submodule pins and notices. Before copying or
adapting implementation code into this repository, check the exact file
license and ensure the receiving project can comply with GPL-3.0 obligations.
Prefer independent implementations based on documented interfaces where
direct code reuse is unnecessary.

## Mapping into this repository

| Our component | External reference to study | Engineering work |
|---|---|---|
| `victory-loader` / `victory-pe` | Mandy `leonida-loader` and `leonida-pe`; G6Recomp PE/recomp tools | Compare PE mapping, imports, relocations, TLS, exception metadata, and module lifecycle. Add differential synthetic tests; keep all guest bytes synthetic in tests. |
| `victory-core` | Mandy Mac host lifecycle and guest address-space implementation | Define one process-wide guest address space, region permissions, thread state, and host-owned resource lifetime. Avoid separate unsynchronised image/stack stores. |
| `victory-hle` | Mandy `leonida-hle` and Mac host shims | Build an Xbox guest-service inventory and implement narrow, testable HLE contracts. Keep guest ABI entry stubs separate from native service implementations. |
| `victory-gpu` / `victory-shader` / `victory-pipeline` | Mandy `d3d12_metal`, Metal shader and presentation code; G6Recomp shader tooling | Compare resource-state translation, descriptor heaps, command submission, shader translation/cache keys, synchronization, and Metal presentation. Port concepts behind our Rust traits; don't import a Windows host backend. |
| `victory` app | Mandy Mac `tools/play.sh` and `packaging/play_launcher.sh` | Build a real macOS CLI/app lifecycle with explicit preflight, user-selected game path, logs, graceful failure, and no implicit game-data copying. Only enable launch when execution support exists. |
| Mac CI | Existing `build.yml` | Add compile/test gates for each native Mac subsystem as it becomes real; do not label a CLI build as playable. |

## Immediate implementation order

1. **Submodule reproducibility:** initialise all pinned submodules recursively in
   developer setup/CI and verify each checkout matches the gitlink SHA. Never
   silently float to upstream HEAD.
2. **Architecture comparison:** produce a source-level comparison for loader,
   CPU execution, HLE, GPU, shader, host window, and launcher. Record where our
   code is already stronger so we do not replace it blindly.
3. **Process memory and module lifecycle:** unify image, stack, TLS, and mapped
   modules under one guest address-space abstraction with transactional mapping
   and permission enforcement.
4. **Execution backend:** define a guest CPU backend interface and test real
   instruction-state transitions, calls, flags, vector state, and callbacks
   using synthetic instruction fixtures. Do not claim a complete x86-64
   translator from the current small synthetic lowering test.
5. **Guest-to-host ABI bridge:** implement explicit guest-call stubs and
   callback dispatch; raw ARM64 function pointers must never be written into a
   guest IAT as if they were x86-64-callable.
6. **Native services and Metal:** implement/test Xbox service contracts and
   resource/shader translation independently before attempting a title.
7. **Mac launcher:** add an AppKit-native front end only after the runtime can
   safely load and execute supported guest modules. Until then the CLI must
   report unsupported execution clearly.

## Current truth

The current `victory` application is a native Apple-silicon CLI build. The
loader, guest address-space, ABI layout, and CPU lowering tests use synthetic
fixtures. They do not constitute a working title loader, complete guest CPU,
Xbox service runtime, native guest-call bridge, or playable game. The external
Mandy Mac project reports reaching gameplay experimentally, but its own README
documents substantial performance, memory, and visual limitations on its
tested machine. Treat that as a valuable reference implementation, not a
guarantee that its entire stack will run on every Mac.

No external repository provides the proprietary game files. Use only a
user-owned, lawfully obtained game installation for any future runtime tests;
never fetch, commit, or redistribute title executables, assets, shader dumps,
or extracted proprietary data.
