# Native macOS architecture: Windows-host removal plan

## Goal and terminology

**Host target: Apple silicon macOS only.** The runtime must be built as a
native `aarch64-apple-darwin` process and use Apple host facilities directly:
Mach VM for guest address-space management, macOS threads/synchronization,
AppKit for windows/input, Metal for graphics, and native macOS audio/storage.
No Windows installation, Windows host loader, Win32 host API forwarding, Wine,
or CrossOver belongs in the Mac execution path.

Xbox is the guest platform, not a Windows PC. Keep only the guest-facing
contracts the Xbox title actually requires: Xbox image/container metadata,
guest x86-64 instructions and calling convention, Xbox imports/HLE, D3D12.X
resource/command semantics, and shader formats. Implement those contracts in
Mac-owned services. Do not route Xbox imports through macOS Windows DLLs or
pretend a Windows PC host is an acceptable fallback.

The existing `cfg(windows)` loader/HLE/D3D12 code is legacy host code, not the
target architecture. It must not be used as a dependency or fallback by the
macOS runtime. Replace each legacy host service with its Mac implementation
and synthetic tests before deleting the old implementation; a blanket delete
would remove Xbox semantics together with the Windows host code.


The target is an Xbox Series X title running as a native Apple-silicon macOS process. "Native" means the host runtime, CPU execution, graphics, audio, input, storage, threading, and presentation use macOS/Apple APIs. It does **not** mean removing the Xbox compatibility layer: the title still expects Xbox system calls, memory rules, file semantics, and D3D12.X command-stream behavior. Those must be implemented or translated on macOS.

Do not mechanically delete every occurrence of "Windows". Some are part of the guest ABI or file formats (PE/COFF, Windows-compatible Xbox imports, DXBC/DXIL), not dependencies on a Windows host. The goal is to remove Windows-host execution and API dependencies from the macOS runtime path while preserving the Xbox-facing contract.

## Current repository reality (audited on `main`)

| Area | Current state | macOS gap |
|---|---|---|
| Game payload | README explicitly says no title code or assets are included. No `.rpf`/title archive or executable was found in the repository audit. | No game payload is present; the port cannot launch a title from this checkout alone. |
| Loader | `victory-loader` maps PE images and has a tiny synthetic x86-64-to-ARM64 leaf test. The production image-loading, TLS, thread, and execution modules are `cfg(windows)`. | A real ARM64 dynamic translator/runtime is missing: general registers, flags, guest stack, memory, calls, exceptions, SIMD, atomics, and thread context are not implemented by the current leaf test. |
| Host imports | `victory-hle` resolves console APIs but its host pass-through is Windows-backed. | Implement macOS services for the required imported API surface; inventory actual imports before claiming coverage. |
| GPU | Most D3D12.X command processing and resource/pipeline modules are Windows-only. `metal.rs` and `metal_backend.rs` are macOS-only but currently provide basic Metal resource/transfer operations and smoke tests. | A Metal implementation of the D3D12.X device, queues, command lists, resources, descriptors, fences, pipelines, residency, and presentation is not present. |
| Shaders | The shader crate parses Xbox DXBC/DXIL and GFX10 code. Its current host emitter produces DXIL for host D3D12; the host validator is Windows-only. | Need a Metal shader backend (MSL or a suitable intermediate representation), Xbox semantic parity, resource/binding translation, and GPU correctness tests. |
| Pipeline/cache | Offline pipeline conversion and shader cache infrastructure exist, but host pipeline creation is Windows-specific. | Define portable cache keys and a Metal pipeline creation/cache path. |
| App/runtime | A native Apple-silicon CLI builds. The actual title execution path remains the legacy Windows-host path; macOS checks are synthetic and do not run a title. | Build a Mac-native app lifecycle, event loop, input, audio, storage, crash reporting, and presentation path, then connect the guest CPU/HLE/GPU backends. |

## Upstream prior art: Mandy-MacOS

We pinned [ProjectLeonida/Mandy-MacOS](https://github.com/ProjectLeonida/Mandy-MacOS) as a source-reference submodule at `third_party/mandy-macos`, commit `b807b205cf42957906d75376bb89fc87355d957f`. See [the integration research and status notes](mandy-macos-integration.md).

Its README reports an experimental native macOS Metal path that reaches the world and hands over player control at roughly 1.8–3 FPS on one M4 Pro / 24 GB system. Treat these as upstream-reported measurements, not independently reproduced results. The same README says the demonstrated host is Mach-O x86-64 under Rosetta 2; its FEXCore ARM64 path reaches WinMain only. Thus it demonstrates substantial native macOS services and Metal graphics work, but does not demonstrate a complete native ARM64 guest-CPU path.

The upstream project is mostly C/C++/Objective-C++ and has a separate build graph. Our workspace is Rust. The pinned submodule is a reviewable source reference, not a build dependency. Do not copy whole subsystems blindly; port individual semantics behind our existing Rust interfaces and preserve per-file origin and licence notices.


## Second upstream reference: translated GFX10 shaders

We also pinned [ProjectLeonida/mandy](https://github.com/ProjectLeonida/mandy) at `third_party/mandy`, commit `99a29d10ee734520c9cf1d164138b605ff636ec5`. Its `leonida-shader` crate is a useful reference for DXBC/DXIL parsing, Xbox native-program extraction, GFX10 decoding, SSA construction, wave/resource semantics and DXIL emission. It emits DXIL for D3D12; it does **not** emit SPIR-V or MSL.

Important correction to the initial audit: Mandy-MacOS also pins a separate GPL-3.0-or-later RDNA2-to-SPIR-V translator under `shaders_vk/translator/` (with an additional `translator-fork/` variant). Its `tools/build_corpus.py` drives that translator over disassembled shader programs produced by the upstream preparation pipeline, then `shaderc_msl` consumes the SPIR-V. This establishes an upstream GFX10/RDNA2 → SPIR-V → MSL route; it does **not** yet establish a drop-in bridge from our Rust `NativeProgram`/GFX10 representation, because the upstream translator currently consumes its own disassembly/work-directory format. We should adapt the interface or port the needed translation semantics, then validate synthetic programs end to end. See [detailed integration notes](mandy-macos-integration.md).

The two pinned repositories are source references, not workspace build dependencies. Their game-derived translated shader corpora, metallibs and extracted title data are not vendored. Use synthetic shader fixtures and compare translator semantics, not proprietary generated payloads.

## Required architecture

1. **Guest CPU execution:** build an ARM64 dynamic binary translation (DBT) engine with explicit guest state. Start with a documented instruction subset and correctness tests, then extend to the title's measured instruction census. Preserve guest flags, exceptions, memory ordering, atomics, vector state, and ABI. Unsupported instructions must fail closed with an address and reason.
2. **Guest address space and loader:** replace reliance on the Windows module loader with a macOS-owned guest address-space model. Parse PE/COFF as an input format, but implement relocation, imports, TLS, unwind metadata, image protections, and module lifecycle in the runtime. Do not equate mapping a PE image with executing it.
3. **Xbox HLE on macOS:** retain console-specific implementations. Replace host pass-through with explicit macOS providers for the imported services actually needed (threads/synchronization, virtual memory, clocks, files, sockets if required, audio, input, and display). Record unresolved imports rather than silently stubbing behavior.
4. **Metal backend:** implement the D3D12.X-facing objects and command semantics over Metal. Preserve resource lifetime, barriers/hazards, queue ordering, fences, descriptor indexing, formats, copies, queries, and presentation. Keep the backend interface platform-neutral and test it with captured/synthetic command streams before title workloads.
5. **Metal shader path:** share Xbox shader parsing and semantic analysis, but add a distinct Metal lowering/emission path. Do not try to feed DXIL to Metal or assume the existing DXIL emitter is portable. Validate arithmetic, wave operations, texture sampling, atomics, derivatives, and stage IO against small reference shaders.
6. **App and validation:** run as an ordinary macOS app/process with native windowing, input, audio, file access, and frame presentation. Gate progress on repeatable end-to-end workloads and measured presented frames on named hardware.

## Work order and acceptance gates

- **Gate A — host-independent core:** build/test PE parsing, guest state, instruction decoding, and shader/container parsing on macOS without linking Windows libraries.
- **Gate B — real guest execution:** execute multi-block synthetic guest programs with memory, stack, calls, flags, SIMD, and exceptions under the ARM64 DBT. Differentially test against a reference x86-64 execution environment.
- **Gate C — Xbox runtime:** resolve a measured import set with macOS implementations; test TLS, multiple guest threads, clocks, file mounts, and shutdown.
- **Gate D — Metal rendering:** replay synthetic D3D12.X workloads through the Metal backend and validate resource contents and rendered pixels.
- **Gate E — title workload:** only after Gates A–D, test user-supplied title files and close gaps using real import/shader/pipeline telemetry.
- **Gate F — performance:** measure presented gameplay frames, CPU/GPU frame time, hitch distribution, and memory on named Apple silicon hardware. A 60 FPS target requires a sustained 16.67 ms frame budget; it is not established by a test shader or a raised FPS cap.

## Rules for incremental changes

- Keep Windows builds working while the macOS path is brought up; remove Windows-only code only after a replacement is tested and all callers are migrated.
- Prefer platform-neutral traits with separate Windows and macOS implementations over spreading platform conditionals through shared semantics.
- Never label a smoke test, synthetic guest program, or empty command submission as game compatibility.
- Do not claim the repository contains title files: it currently contains the compatibility/runtime source and synthetic tests only.
