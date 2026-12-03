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

- `shaders_vk/translator/`: the GPL-3.0-or-later RDNA2-to-SPIR-V translator copy used by the upstream shader corpus pipeline. Its `ORIGIN.md` records the copied source revision and local changes.
- `shaders_vk/translator-fork/`: a related GPL-3.0-or-later fork with additional wave-emulation and translation fixes. Its `ORIGIN.md` records the copied base revision, patch and opt-in flags.
- `shaders_vk/tools/build_corpus.py`: drives the translator over the upstream preparation pipeline's disassembled shader work directories and writes SPIR-V plus indexes/manifests. It expects that upstream work-directory layout; it is not a direct Rust API for our `NativeProgram` values.
- `shaderc_msl/tools/shaderc_msl.py`: an offline recipe that applies SPIR-V rewrites, runs SPIRV-Cross to emit MSL 3.1, invokes Apple's Metal compiler, and writes content-addressed metallibs plus manifest rows.
- `shaderc_msl/include/gta6rt_shaderc_msl/catalog.h` and `shaderc_msl/src/catalog.cpp`: a manifest/catalogue contract used by the Metal backend to resolve shader names, metallib paths, descriptor tables, push buffers and specialized mesh/compute routes.
- `metal/` and `d3d12_metal/`: the actual Metal device/backend and D3D12-facing adapter. Their `ORIGIN.md` files distinguish copied, compiled-by-path, reimplemented and original code.

The upstream's reported corpus is about 29,000 Metal shaders. Its shader status notes show that correctness work remains substantial: stencil-plane handling, shader translation edge cases, mesh paths, descriptor binding, synchronization, and visual artifacts are active areas. These are upstream reports, not results reproduced in this repository.

### Work completed in this repository after the first audit

- Added `victory_shader::msl_catalog`, a Rust reader for the upstream shader manifest's common v2/v3 columns. It parses shader identity, stage, entry kind, relative metallib path, push-buffer slot, descriptor-table mappings, vertex-as-kernel flag, translation passes, descriptor arrays, mesh route, and the extended compute exchange-buffer fields.
- Added synthetic tests for comment/header handling, names beginning with `#`, relative roots, descriptor mappings, mesh route metadata, compute exchange-buffer metadata, and malformed rows.
- This is catalogue metadata support only. It does **not** translate GFX10 to SPIR-V, compile MSL, load a metallib into Metal, or execute a D3D12.X pipeline. The parser is not yet wired into `victory-gpu`.

### Next implementation steps

1. Prototype the upstream translator boundary: document the exact disassembly records and metadata it requires, then build a small synthetic fixture that can be translated without any title files. Determine whether to adapt our Rust GFX10 decoder output to that input or port the needed translator semantics into the existing Rust IR.
2. Reproduce the minimal SPIR-V → MSL recipe on that synthetic output: binding-set rewriting, MSL version, argument-buffer policy, and recipe/toolchain fingerprints.
3. Add a macOS-only metallib builder using the installed SPIRV-Cross and Apple Metal tools; make missing tools a clear, tested error and never silently substitute DXIL.
4. Connect the catalogue to a Metal pipeline cache with cache keys covering SPIR-V bytes, translator revision, pre-pass recipe, SPIRV-Cross version, Metal compiler version, device and OS compatibility.
5. Only then implement D3D12.X pipeline creation against the resulting Metal libraries and add synthetic render/compute conformance tests.


## Second upstream reference: Leonida GFX10 translator

We also pinned [ProjectLeonida/mandy](https://github.com/ProjectLeonida/mandy) as a source-reference submodule at `third_party/mandy`, commit `99a29d10ee734520c9cf1d164138b605ff636ec5`. It is a separate repository from Mandy-MacOS. Both upstream projects describe GPL-3.0 licensing; retain their original licence files and notices when reviewing or porting source.

### What its translated shader work actually provides

The `d3d12/crates/leonida-shader` crate is a Rust GFX10/Xbox shader translator. It parses DXBC/DXIL containers and Xbox-specific XDAT/XBCH/FSSM metadata, extracts precompiled GFX10 programs, decodes GFX10 instructions, builds an SSA-like IR, lowers Xbox wave/resource semantics, and emits host **DXIL** for D3D12. Its host validator and pipeline checks are Windows/D3D12-specific.

This is valuable to us because our `victory-shader` crate has nearly the same architectural layers: DXBC/DXIL parsing, native GFX10 extraction, instruction decode, IR, resource analysis and host emission. We can use the pinned translator as a behavioural reference and compare supported opcodes, IR effects, resource layouts and semantic tests. We must not assume its emitted DXIL is usable by Metal.

### The Metal shader path is a separate pipeline

Mandy-MacOS `shaderc_msl/tools/shaderc_msl.py` takes **SPIR-V input**, not the DXIL emitted by `leonida-shader`. Its documented flow is:

1. Apply SPIR-V transformations, including descriptor-set/binding rewrites and stage-specific workarounds.
2. Run SPIRV-Cross with MSL 3.1 and argument-buffer options.
3. Compile MSL using Apple's `metal` compiler and package a `.metallib`.
4. Store the result by a content-derived key and write a manifest row with stage, entry point, bindings, translation passes and specialized routes.

Its cache fingerprint includes SPIR-V bytes, translator/source fingerprints, recipe version, tool versions and pre-pass parameters. This is a sound cache-design reference.

The `shaderc_msl` origin notes say its SPIR-V corpus is generated by a separate translator copy, not by converting the DXIL emitted by `leonida-shader`. The important newly verified detail is that this translator copy is present in Mandy-MacOS itself under `shaders_vk/translator/`, with a related `translator-fork/` variant. Its `tools/build_corpus.py` invokes `translator/tools/rdna2spirv.py` over disassembled programs from the upstream `make_game` work directory, using wave64 emulation and Apple-specific float-control/vertex-lane options. This provides a real upstream RDNA2/GFX10 → SPIR-V → SPIRV-Cross → MSL → metallib pipeline. It is **not yet a direct bridge from our Rust `NativeProgram` data**: the upstream entry point consumes its own disassembly format and work-directory layout. Our next task is to define and test that boundary using synthetic fixtures, or port the translator's required semantics into our Rust IR. Do not route DXIL emitted by `leonida-shader` into SPIRV-Cross.

### How to use translated results safely

- Use the upstream translator's source, opcode semantics, IR, documentation and synthetic tests as technical references, subject to its licence.
- Use only synthetic, original shader fixtures in our CI and tests.
- Do not copy the upstream title-derived SPIR-V corpus, metallibs, shader dumps, extracted game containers, or game assets into our repository. Those are generated from a proprietary title package and are not made redistributable by the translator's open-source licence.
- Do not import their precompiled shader corpus as our own cache. Recreate our own outputs from original synthetic inputs and record toolchain fingerprints.
- Keep the two submodules pinned; review updates deliberately and record the exact upstream commit used for any ported code.

### Verified disassembly contract: the adapter is more than instruction text

A closer read of the pinned `shaders_vk/translator/tools/shader_disasm.py` and `shader_ir.py` establishes the exact input boundary:

- Each `.s` file starts with a comment header naming the shader and its code range, for example `; <name> code 0x<start>..0x<end> (...)`.
- Each instruction is tab-indented and carries its exact original machine bytes in an `; encoding: [0x.., ...]` comment. `shader_ir.parse_file` uses the encoded byte length to advance the instruction PC; the annotation is not decorative.
- The parser separates mnemonic, operands and modifiers into its shader IR. The upstream disassembler normally obtains this syntax from LLVM's AMDGPU disassembler; the same tool also has a pure-Python RDNA2 decoder backend.
- Our `gfx10::decode` follows reachable control flow and can omit inline data, while `Instruction::text` emits our SP3-style spelling. It is therefore not yet proven that writing those strings directly produces parser-compatible LLVM-style records, correct branch PCs, or a complete shader listing.
- The `NativeProgram` carries useful stage, wave-size, IO and code information, but the adapter still needs to preserve code offsets/gaps and supply any stage/resource metadata expected by the translator entry point.

The first synthetic adapter test should use a tiny contiguous instruction stream with no embedded data, emit the header plus one exact encoding annotation per instruction, and verify that `shader_ir.parse_file` reconstructs the same instruction boundaries and PCs. Only after that passes should we add branch targets, non-contiguous code/data regions, pixel interpolants, and stage/resource metadata. This is a format-conformance test, not evidence that a complete game shader translates.

### Concrete implementation sequence

1. Differentially compare our GFX10 decoder and IR against `third_party/mandy/d3d12/crates/leonida-shader` on synthetic opcode fixtures. Prioritize wave32/wave64, EXEC masks, LDS, buffer/image operations, atomics, descriptor indexing and mesh stage IO.
2. Define a backend-neutral shader IR contract that does not encode D3D12 register/binding assumptions as universal semantics.
3. Decide and prototype one genuine Metal route: direct GFX10 → MSL, or a verified GFX10 → SPIR-V stage followed by the Mandy-MacOS SPIR-V → MSL recipe. Prove the intermediate with SPIR-V validation and shader-level reference tests before wiring it into the runtime.
4. Port the manifest/cache contract only after the compiler emits valid Metal libraries. Include translator revision, IR version, recipe, SPIRV-Cross version, Metal compiler version, device family and OS compatibility in cache identity.
5. Add synthetic compute and graphics shaders with pixel/buffer readback; fail closed on unsupported instructions and unsupported SPIR-V capabilities.

### Current status correction

The existing `victory_shader::msl_catalog` parser is only manifest metadata support. The successful Apple Silicon CI currently proves MSL compilation/render/readback for its standalone smoke test; it does not prove Xbox GFX10 → SPIR-V → MSL translation. No title shader corpus or title payload has been imported.


## Source-level comparison performed against the pinned GFX10 translator

A Git tree/blob comparison was performed between our `source/crates/victory-shader/src` and upstream `d3d12/crates/leonida-shader/src` at the pinned commits. Several files are byte-for-byte identical (matching Git blob SHA), so copying them again would add no value:

- `bvh.rs`
- `dxbc.rs`
- `dxil.rs`
- `gfx10/fields.rs`, `gfx10/mod.rs`, `gfx10/opcodes.rs`, `gfx10/sp3.rs`
- `spill.rs`
- `emit/threading.rs`
- The `gfx10/` directory tree and `emit/cube_lod_tests.rs` also have matching tree/blob identities.

The more useful differences are in the higher-level semantic analysis and emitter. At the pinned comparison, the upstream `ir.rs` has four additional named routines/tests (`unspill_scan`, `count`, `graph`, plus an unspill regression test); `resource.rs` has four additional routines/tests (`for_each_leaf`, `plain_lane`, plus two regression tests). The upstream `emit/lower.rs` is substantially larger (about 16,945 lines vs 14,124) and contains additional DXIL-lowering routines/tests around mesh lowering, LDS, wave operations, resource loads, loop handling and numerical behavior. Some of those changes are upstream D3D12-specific and should not be imported into the Metal backend without checking their contracts.

This comparison is a source-audit result, not a claim that every upstream change is correct or suitable. The next safe port is to inspect the small IR/resource deltas individually, bring over only changes whose semantics are needed, retain upstream attribution/licence headers, and add synthetic regression tests. Do not replace the whole emitter wholesale.


## Code ported from the pinned GFX10 translator

After comparing the full source, two higher-level semantic-analysis modules were safe to port as complete files because the upstream versions had no unique public function names in our version and were a strict superset of our existing API surface:

- `victory-shader/src/ir.rs`: adopted upstream's guarded unspill scan. It first checks whether the code contains lane save/restore instructions before doing the expensive analysis, and caches decoded instruction fields/effects during the scan for reuse by IR construction. Upstream adds targeted tests comparing the fast path and full scan across wave32/wave64 cases.
- `victory-shader/src/resource.rs`: adopted upstream's additional source-leaf traversal and constant-lane spill tracing, with regression coverage for nested source graphs and guarded descriptor accesses at control-flow joins.

Both files now include an explicit upstream path, pinned commit and GPL-3.0 provenance note. These are CPU-side GFX10 semantic-analysis improvements; they do not create an MSL emitter or make the existing DXIL output consumable by Metal.

The Apple Silicon CI run must pass before these imports are considered validated. If it fails, revert or adapt the affected file rather than weakening tests.
