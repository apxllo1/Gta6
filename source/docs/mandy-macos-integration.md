# Mandy-MacOS integration research

Research snapshot: 2026-12-01

Upstream: [ProjectLeonida/Mandy-MacOS](https://github.com/ProjectLeonida/Mandy-MacOS)  
Pinned reference commit: [b807b205cf42957906d75376bb89fc87355d957f](https://github.com/ProjectLeonida/Mandy-MacOS/commit/b807b205cf42957906d75376bb89fc87355d957f)  
License: GPL-3.0 (the upstream README describes its own code as GPL-3.0-or-later; third-party components retain their individual licences).

## What the upstream project reports

The upstream README describes an experimental macOS host for an Xbox Series game package. It explicitly says it contains no game files, code or assets from the game, and that users must supply their own package.

The reported Metal path is materially further along than this repository's current smoke tests:

- Boot, menus, intro movie, first-run pages and story load are reported working.
- A lit world, HUD, player-control handoff, keyboard/controller input and audio are reported working, with visual faults.
- The README reports roughly 1.8–3 frames/s and runs ending 1–3 minutes into the world under memory guards.
- The README says testing was on one M4 Pro MacBook Pro with 24 GB RAM and macOS 27.0.1. This is an upstream self-report, not independently reproduced by this project.

### Important meaning of “native”

This is a native macOS host and native Metal graphics path, but the upstream README does **not** describe fully native ARM64 game-CPU execution:

- The game executable remains x86-64 Windows PE.
- The demonstrated host binary is Mach-O x86-64 running under Rosetta 2.
- An embedded FEXCore ARM64 path is reported to reach the game's WinMain only; it is not reported to reach gameplay.
- Therefore the useful breakthrough for our project is the macOS services + Metal graphics integration, not proof that a complete ARM64 DBT is already solved.

## Architecture worth studying

| Upstream area | Role | Our corresponding area |
|---|---|---|
| `loader/` | PE image mapping, relocations, imports, TLS and packaged DLL loading | `victory-loader` |
| `isa/` | Rosetta/FEX execution integration and guest entry/call bridges | `victory-loader` / future guest CPU crate |
| `os/`, `seh/` | macOS host primitives and exception/unwind handling | `victory-hle` and loader |
| `shims_core/`, `shims_gdk/` | Win32/Xbox/GDK compatibility services | `victory-hle` |
| `metal/` | Native Metal device, queues, resources, command execution and presentation primitives | `victory-gpu` |
| `d3d12_metal/` | D3D12-facing command/resource semantics mapped onto Metal | `victory-gpu` |
| `shaderc_msl/` | SPIR-V prepasses, SPIRV-Cross MSL emission, Apple Metal compilation and content-addressed metallib catalogue | `victory-shader` / `victory-pipeline` |

The shader path is especially important: upstream translates console shader code to SPIR-V, then uses SPIRV-Cross to emit MSL and Apple's Metal compiler to create Metal libraries. Our current shader emitter produces DXIL for D3D12; DXIL is not a Metal shader input. We should reuse our GFX10 parsing/analysis and build a separate MSL path rather than trying to route DXIL into Metal.

## What is and is not imported

The upstream source is tracked as a pinned Git submodule at `third_party/mandy-macos`. This keeps the original project intact, preserves its history and licence notices, and makes comparison/review reproducible. It is not linked into our Rust workspace or compiled by our CI.

No upstream game payload, generated shader corpus, extracted models/textures/audio, runtime caches, save data, or executable is copied into this repository.

The upstream project is mostly C/C++/Objective-C++ and has its own build graph. Our runtime is a Rust workspace. Blindly copying its Metal backend into `victory-gpu` would add an unbuilt second implementation and platform-specific dependencies without integrating the existing D3D12.X ABI. Port code selectively behind our existing Rust backend boundary, preserving per-file origin and licence notices.

## Integration plan

1. **Loader and execution comparison:** map upstream PE/TLS/import/exception responsibilities against `victory-loader`; keep the distinction between Rosetta execution and the incomplete FEX ARM64 path explicit.
2. **Host services:** inventory upstream macOS VM, thread, synchronization, clock, file and module services; implement only the required Xbox import surface in `victory-hle`, with synthetic tests.
3. **Metal backend seam:** compare upstream resource lifetime, queue ordering, fences, descriptors, barriers, heaps and presentation with our current `MetalBackend` resource/transfer API. Extend the Rust backend incrementally; do not claim D3D12.X command-list coverage until implemented.
4. **MSL shader toolchain:** prototype SPIR-V → MSL → metallib as a separate backend path. Record exact SPIRV-Cross and Metal compiler versions and hash all translation inputs in cache keys.
5. **Conformance before game workloads:** test buffers, textures, render/compute pipelines, resource transitions, descriptor updates, synchronization and pixel readback with synthetic workloads before attempting user-supplied title files.
6. **Measure honestly:** publish device, macOS version, CPU execution mode (Rosetta/FEX/native), presented frame rate, run duration, visual correctness, and memory footprint separately.

## Acceptance gates for our port

- **A — host-independent core:** PE, Xbox ABI and shader parsing compile/test on macOS without Windows host libraries.
- **B — guest execution:** multi-block x86-64 guest tests cover memory, stack, calls, flags, SIMD and exceptions on the selected execution backend.
- **C — macOS HLE:** a measured set of imports is implemented and tested with synthetic guest programs.
- **D — Metal command semantics:** synthetic D3D12.X workloads execute through Metal and pass resource/pixel/synchronization checks.
- **E — title workload:** only then test user-provided title files, recording unresolved imports, shader gaps and pipeline failures.
- **F — performance:** report repeatable presented gameplay frame times and memory on each explicitly tested Apple-silicon device.

A Metal smoke test, PE mapper, WinMain marker, or successful story-load transition is not by itself proof of playable gameplay.

## Follow-up source audit: shader toolchain and catalogue

The pinned upstream snapshot also contains:

- `shaders_vk/translator-fork/`: a GPL-3.0-or-later fork of Leonida's RDNA2-to-SPIR-V translator, with its own `ORIGIN.md` describing the copied base revision and added translation flags.
- `shaderc_msl/tools/shaderc_msl.py`: an offline recipe that applies SPIR-V rewrites, runs SPIRV-Cross to emit MSL 3.1, invokes Apple's Metal compiler, and writes content-addressed metallibs plus manifest rows.
- `shaderc_msl/include/gta6rt_shaderc_msl/catalog.h` and `shaderc_msl/src/catalog.cpp`: a manifest/catalogue contract used by the Metal backend to resolve shader names, metallib paths, descriptor tables, push buffers and specialized mesh/compute routes.
- `metal/` and `d3d12_metal/`: the actual Metal device/backend and D3D12-facing adapter. Their `ORIGIN.md` files distinguish copied, compiled-by-path, reimplemented and original code.

The upstream's reported corpus is about 29,000 Metal shaders. Its shader status notes show that correctness work remains substantial: stencil-plane handling, shader translation edge cases, mesh paths, descriptor binding, synchronization, and visual artifacts are active areas. These are upstream reports, not results reproduced in this repository.

### Work completed in this repository after the first audit

- Added `victory_shader::msl_catalog`, a Rust reader for the upstream shader manifest's common v2/v3 columns. It parses shader identity, stage, entry kind, relative metallib path, push-buffer slot, descriptor-table mappings, vertex-as-kernel flag, translation passes, descriptor arrays, mesh route, and the extended compute exchange-buffer fields.
- Added synthetic tests for comment/header handling, names beginning with `#`, relative roots, descriptor mappings, mesh route metadata, compute exchange-buffer metadata, and malformed rows.
- This is catalogue metadata support only. It does **not** translate GFX10 to SPIR-V, compile MSL, load a metallib into Metal, or execute a D3D12.X pipeline. The parser is not yet wired into `victory-gpu`.

### Next implementation steps

1. Add a GFX10-to-SPIR-V translation stage using the pinned translator as a behavioural/reference source. Keep its provenance and licence with any code actually copied; do not copy generated title shader corpora.
2. Port the SPIR-V pre-pass and shader recipe contract, including binding-set rewriting, MSL version, argument-buffer policy, and recipe/toolchain fingerprints.
3. Add a macOS-only metallib builder using the installed SPIRV-Cross and Apple Metal tools; make missing tools a clear, tested error and never silently substitute DXIL.
4. Connect the catalogue to a Metal pipeline cache with cache keys covering SPIR-V bytes, translator revision, pre-pass recipe, SPIRV-Cross version, Metal compiler version, device and OS compatibility.
5. Only then implement D3D12.X pipeline creation against the resulting Metal libraries and add synthetic render/compute conformance tests.
