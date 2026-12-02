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
