# G6Recomp integration notes

## Pinned source

- Upstream project: [zsy-miao/G6Recomp](https://github.com/zsy-miao/G6Recomp)
- Pinned commit: `82ccaa5d4b3fdc1edb9cdd95c8dbab4ee7cde352`
- Submodule path: `third_party/g6recomp`
- Licence reported by upstream: GPL-3.0-or-later
- The original README still names the former `Kajcsi/G6Recomp` clone URL; the accessible canonical repository is now under `zsy-miao/G6Recomp`.

This submodule is a reviewable source reference, not a workspace dependency. It is not copied into our Rust crates wholesale.

## What it is — and is not

Upstream describes an Xbox Series X|S x86-64 runtime targeting native Windows x64. The guest's x86-64 code runs directly on an x86-64 host CPU; the runtime replaces console services and translates D3D12.X behavior to desktop D3D12. Its analysis tools include PE/function/import inspection and a fallback recompiler.

The upstream README labels the project early development and says nothing is playable yet. It contains no game code, data, or assets. Its documented build requires Windows, Visual Studio/Windows SDK, LLVM `clang-cl`, and CMake. The no-game CI configuration is intended to build the tools and fixture tests without title files.

## Potentially useful reference areas

These are candidates for source-level comparison, not promises that the code can be reused unchanged:

- PE/COFF and unwind metadata readers.
- x86-64 instruction/function analysis and pre-flight scanning.
- Import resolution policy and Xbox/GDK service semantics.
- Virtual-memory tracking and placeholder/physical-page behavior.
- D3D12.X device, queue, command-list, resource and descriptor contracts.
- Shader extraction/conversion interfaces and synthetic fixture tests.

## macOS adaptation boundary

G6Recomp does not provide the host architecture or graphics backend we need:

1. Apple Silicon needs x86-64 guest execution translated to ARM64; direct x86-64 execution is not available as a native ARM64 process.
2. Windows imports, TLS/TEB assumptions, fibers, memory mapping and thread services need macOS implementations while preserving the guest ABI.
3. D3D12 host objects and DXIL pipelines need a Metal implementation or a validated intermediate route to MSL.
4. Windows windowing, input, audio, storage and presentation services need native macOS equivalents.

The intended approach is to compare the upstream contracts with `victory-loader`, `victory-hle`, `victory-gpu` and `victory-shader`, then port only small, independently tested pieces. Every copied or adapted file must retain its original copyright/licence notices and be recorded in provenance documentation.

## Data and test policy

- Use original synthetic fixtures and legally obtained public test inputs only.
- Do not add game archives, executables, title-derived disassembly, shader dumps, translated title shaders, metallibs or assets.
- The upstream GPL licence applies to its code; it grants no rights to the game or to generated title data.
- Keep the submodule pinned until an update is deliberately reviewed and tested.

## First comparison tasks

1. Compare PE readers, exception/unwind parsing and import policy with our Rust crates.
2. Compare memory-tracker behavior and tests against our guest-memory abstraction.
3. Compare D3D12.X queue/resource/descriptor contracts with the current Metal backend gaps.
4. Compare shader extraction metadata with `NativeProgram` and the Mandy GFX10-to-SPIR-V adapter boundary.
5. Select one narrow semantic improvement, port it with attribution, and add a synthetic regression test before taking another.


## Pinned-source implementation review

The following details were checked against the exact submodule commit above, rather than the upstream moving default branch:

- `runtime/cpu/CMakeLists.txt` builds `cpuid.cpp` and `dispatch.cpp`. Its generated guest code assumes an x86-64 host with AVX2 (`/arch:AVX2`). This is a hard architectural mismatch for an Apple Silicon process, not just a compiler-flag issue.
- `runtime/loader/CMakeLists.txt` describes a loader that maps guest modules, binds imports, registers exception tables, provides static TLS, and initializes modules so code can run directly on the host CPU. It also builds Windows TLS-donor DLLs and links Windows loader/kernel facilities. The loader design is useful to study, but its host execution and TLS mechanism cannot be transplanted unchanged.
- The loader source is split into distinct import-registry, loader, HLE-loader, patcher, stubs, crash-reporting, and thread-support units. This is a useful responsibility map for comparing our loader/HLE boundaries.
- `runtime/gpu/CMakeLists.txt` builds command, device, frame-clock, memory-tracker, and proxy units; it links `d3d12` and `onecore`. The memory-tracker and queue/resource ownership concepts are worth comparing, while the backend itself is Windows/D3D12-specific.
- The pinned `runtime/gdk/src` separates async, error, save, runtime, task-queue, thread, and user services. These are console-service semantics, not portable host implementations; each service needs an explicit macOS contract and test before it can be considered supported.

### Practical comparison outcome

| Area | Upstream reference | Our required Mac-side work |
|---|---|---|
| Guest CPU | x86-64 host dispatch and AVX2 generated code | ARM64 translation/runtime with full guest register, flags, stack, memory and call state |
| Module loading | PE mapping, import binding, exception tables and TLS | Preserve PE/Xbox guest semantics while implementing Mach-O/macOS host memory, TLS and exception integration |
| GPU memory | Console-style memory tracker plus D3D12.X device | Define guest GPU address/resource semantics independently of Metal object lifetime and synchronization |
| GPU commands | D3D12 command queues/lists and proxy | Translate command/resource behavior to Metal; D3D12 calls are not a Metal abstraction |
| Console services | GDK async, task queue, save, thread and user services | Implement only services actually required by a documented guest contract, with deterministic synthetic tests |

No upstream runtime source has been copied into our implementation as part of this review. The most useful immediate outcome is a clearer separation between portable guest semantics and host-specific mechanisms. Future reuse must be narrow, GPL-compliant, attributed per file, and tested against synthetic inputs.


### CPU ABI details confirmed from the pinned headers

A closer read of `runtime/cpu/include/g6/cpu/context.h`, `guest.h` and `dispatch.h` confirms why this cannot be treated as an ARM backend that only needs a new code emitter:

- `GuestContext` stores the 16 x86 general-purpose registers, 16 full-width YMM registers and a GS base. Generated code and helpers use x86 AVX intrinsics, including 256-bit vector operations.
- The upstream model treats guest virtual addresses as host addresses and accesses them through pointer casts plus `memcpy`/atomic intrinsics. That relies on the Windows x64 process mapping guest pages directly into the host address space.
- Generated functions receive a `GuestContext&`, and indirect calls/jumps resolve through a registered guest-address-to-host-function table. Unknown targets fault; the runtime does not fall back to interpreting original instructions.
- Its comments say status flags and direction state are locals inside generated functions and are not preserved across guest calls under its assumed Win64 ABI. That is an explicit upstream ABI choice, not a general x86 emulation rule we can blindly adopt for every guest boundary.

For our ARM64 runtime, the equivalent contract must be designed explicitly: a stable guest context, guest-address translation and access checks, x86 flag semantics at instruction boundaries, vector-state policy, guest call/return and stack behavior, and a defined fault/exception path. The current `lower_leaf` smoke test is intentionally much smaller: one integer register and a straight-line return. It is not yet a CPU backend.

### Current loader boundary

Our `victory-loader::GuestImage::map` is a useful synthetic PE32+ mapping primitive: it validates image/section ranges, zero-fills virtual tails and applies DIR64 base relocations. It deliberately does not bind imports, initialize TLS or execute an entry point. Therefore the next loader milestone should not be “load the title”; it should be a no-game, synthetic module lifecycle test that adds one contract at a time (for example, import-slot binding against a tiny in-memory export table), with unsupported behavior rejected explicitly.
