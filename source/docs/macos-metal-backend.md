# macOS Metal backend: implementation plan

Status: partial implementation. The Metal bring-up now allocates shared buffers, submits buffer blits, and allocates private RGBA8 render-target textures. A standalone Swift test also compiles MSL, renders an offscreen triangle, and verifies pixel readback on Apple silicon. The runtime is not yet connected to this backend, and no game rendering or gameplay is claimed.

## Goal

Add a first-party macOS graphics backend to VIctory. Keep the game's Xbox D3D12.X-facing ABI and the existing console resource/shader analysis. Replace the Windows-only host-D3D12 execution path with a native Metal implementation on macOS. Do not require Wine, CrossOver, a Windows installation, a paid service, or a remote translation service.

The target is a compatibility runtime, not a source-code port of the game. A compatible executable and its required assets are still needed. CPU execution, OS/API compatibility, graphics, audio, input, and storage are separate requirements; a Metal backend alone cannot launch the game.

## What exists on `main` today

- `victory-gpu/src/lib.rs` describes D3D12.X on host D3D12. Its `host`, `draw`, resource upload/texture, and related execution modules are gated to Windows.
- `victory-gpu/src/host.rs` directly owns Win32 windowing, DXGI, D3D12 device/queue/fence and descriptor heaps. It is not a portable backend abstraction.
- `victory-gpu/src/pipeline.rs` only stores/creates translated host pipelines on Windows. The current pipeline path is D3D12-specific.
- `victory-shader/src/emit` builds a PC DXIL container and documents D3D12 root-signature/descriptor-heap binding conventions. Metal cannot consume that DXIL container as a native Metal shader.
- `victory-shader/src/native.rs` already parses Xbox DXIL container metadata and extracts native GFX10 program payloads. The GFX10 decoder/IR and shader analysis are valuable reusable foundations.
- `victory-gpu/src/resource.rs`, `list.rs`, `queue.rs`, `device.rs`, and related modules contain substantial console ABI and resource semantics, but host execution is currently Windows-specific.
- The non-Windows HLE path currently returns `no host` for shader precompile/cache operations. This is an explicit missing backend, not a working Metal path.

## Verified progress on `dev`

- The macOS-only `victory-gpu::metal` module acquires the default Metal device and command queue.
- It allocates CPU-visible shared buffers with bounds-checked reads and exclusive writes.
- It submits a native Metal blit encoder to copy buffer ranges and checks command-buffer completion.
- It allocates private RGBA8 2D textures for render-target and shader-read use.
- The committed Swift integration test compiles MSL, creates a render pipeline, draws an offscreen triangle, and verifies the center pixel.
- Apple-silicon CI compiles and runs the Rust Metal tests, guest-image tests, and the current ARM64 leaf-translation tests.

These are backend bring-up tests, not tests of the GTA 6 executable. The Rust Metal resource objects are not yet used by the D3D12.X command-list path. The current host shader emitter still produces DXIL for D3D12; a Metal shader lowering/emission path is not implemented.

## Backend design

Keep the guest-facing ABI stable. Introduce a host-backend boundary beneath it:

1. **Guest/console layer:** D3D12.X objects, Xbox resource layouts, descriptor semantics, command-list ABI, fences and console synchronization remain guest-facing and platform-independent wherever possible.
2. **Backend-neutral GPU work:** represent resource creation, barriers, copies, dispatches, draws, queries and presentation as typed operations. Do not leak D3D12 COM objects or Windows handles into this layer.
3. **Shader translation:** consume the existing GFX10 decode/IR and lower to a backend-neutral shader representation or directly to MSL. Do not generate DXIL and then attempt to feed it to Metal.
4. **macOS backend:** create Metal devices, queues, buffers, textures, samplers, pipeline states, argument/resource bindings, command buffers and drawable presentation using Apple's native Metal APIs.
5. **Windows backend:** preserve the existing D3D12 implementation behind the same boundary; do not regress or replace it while the Metal path is incomplete.

## Implementation order and acceptance gates

### M0 — backend seam and host-independent tests

- Identify every Windows-only GPU execution dependency and classify it as guest ABI, backend operation, diagnostics, or Windows host integration.
- Define backend-neutral descriptors for resource formats, resource states, pipeline layouts, shader stages, draw/dispatch arguments and synchronization.
- Add unit tests for format mapping, resource layout calculations, descriptor indexing, state translation and command ordering that do not require a GPU.
- Keep the existing Windows path compiling and preserve its behavior.

Acceptance: non-Windows builds compile the guest-facing GPU model without pretending that commands have executed. Tests validate only host-independent semantics.

### M1 — native Metal bring-up

- Add a macOS-only backend module using native Metal APIs; keep platform-specific dependencies target-gated.
- Enumerate/select an Apple GPU, create a command queue, allocate a buffer and texture, submit a command buffer, and present a cleared drawable.
- Add a small standalone integration test/app path that proves actual Metal submission and presentation on a Mac.
- Add explicit capability reporting and useful errors when Metal/device/presentation support is unavailable.

Acceptance: a real Metal command buffer is submitted and a visible frame is presented on Apple Silicon. No game support is claimed at this stage.

### M2 — simple graphics and shader translation

- Define a Metal shader representation and a first MSL emitter for a deliberately small, tested subset of the existing shader IR.
- Start with simple vertex/pixel shaders, basic buffers/textures/samplers, and a basic render pipeline.
- Add differential/reference tests for arithmetic, control flow, interpolation, texture sampling and output formats.
- Reject unsupported shader instructions explicitly; never silently substitute a fake shader or report a successful draw.

Acceptance: known test shaders render correctly through Metal and match reference output within documented tolerances.

### M3 — real D3D12.X resource and command semantics

- Implement resource heaps, placed/committed resources, views, descriptor heaps, root signatures, barriers, copies, command allocators/lists, queues and fences on Metal.
- Preserve console virtual-address and texture-tile/swizzle behavior, with explicit translation to Metal storage and texture layouts.
- Implement lifetime tracking so resources remain alive until GPU work completes.
- Build deterministic conformance tests for synchronization, aliasing, resource transitions and descriptor updates.

Acceptance: recorded test workloads produce correct output and pass resource/synchronization stress tests.

### M4 — advanced shader and GPU features

- Expand MSL lowering to cover the actual GFX10 instruction patterns found in the target executable.
- Handle wave operations, group-shared memory/barriers, atomics, UAV access, mesh/task stages, geometry/tessellation equivalents, barycentrics, depth/stencil and ordered/rasterizer-ordered behavior where required.
- Implement shader/pipeline caches keyed by translator version, device capabilities and all translation settings.
- Profile CPU overhead, GPU occupancy, shader compilation and memory bandwidth.

Acceptance: coverage is measured against captured real shader/pipeline inventories; unsupported features are reported with actionable diagnostics.

### M5 — game integration and device tiers

- Only after CPU/runtime compatibility exists, connect the game boot path to the Metal backend.
- Add dynamic resolution, texture residency budgets, streaming limits, scalable quality presets and GPU capability-based feature selection.
- Treat the MacBook Neo as a constrained-memory test target; treat higher-memory Macs as separate performance tiers.
- Record frame times, memory pressure, crashes, shader misses and visual correctness. Do not promise a frame rate before measurements.

Acceptance: the actual game reaches repeatable gameplay, with correct visuals/audio/input and measured stability on each explicitly listed device. A device that cannot meet requirements is listed as unsupported rather than masked by a misleading preset.

## Important constraints

- A native Metal renderer is only one component. A real x86-64-to-ARM64 execution engine and the required Xbox/Windows API compatibility are still needed.
- Metal does not accept the current emitted DXIL as its native shader format. Reusing the GFX10 decoder/IR is the sensible path; reusing the DXIL container itself is not.
- The current code's substantial D3D12 implementation is valuable, but it is not already a cross-platform Metal backend.
- No performance target (including 60 FPS) is guaranteed. It must be measured on real hardware.
- All game executable/assets remain user-provided. Do not commit proprietary game data or generated game assets to the repository.
