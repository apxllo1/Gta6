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

## Explicit guest-call contracts

`victory-loader::guest_call` adds a metadata-only contract between a resolved
import target and the existing scalar Windows x64 frame model. A contract
requires an explicit caller-supplied signature; PE import names and ordinals
are not used to guess argument or return types. The current contract subset
covers integer and raw f64 scalar arguments, with void/integer/f64 return
classes.

Contract creation rejects unresolved imports and delay-load imports that have
not passed through a runtime resolution path. Preparing a call checks argument
count and scalar kinds before using the existing frame marshaller. The result
retains the import/target identity and expected return class, but it does not
allocate or write a guest stack, create a thunk, invoke an HLE implementation,
or enter guest code. Structs, vectors, callbacks, variadic calls, exception
unwinding, and the ARM64-to-x86-64 transition remain unsupported.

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

## Additional research index audit

The curated index at [awesome-gta6-reverse-engineering](awesome-reverse-engineering-audit.md) has been reviewed. It is a directory of tools and research, not a source of game files. The directly actionable addition is a generic, MIT-licensed RDNA2 instruction corpus from wifi-revenge/rdna-isa-ref, now used by victory-shader differential tests. The audit records the exact upstream revision, test scope, other candidate tools, and the decision not to use leaked executables, key material, proprietary shader dumps, or extracted title assets.

## Source-level findings from the pinned revisions

The first direct comparison confirms that Mandy's Rust loader is not itself a
native macOS loader. At the pinned Mandy revision, its
`d3d12/crates/leonida-loader/Cargo.toml` places `windows-sys` under
`[target.'cfg(windows)'.dependencies]`. Our
`source/crates/victory-loader/Cargo.toml` has the same platform boundary and
matching Windows API feature family. This is a useful architectural comparison,
but it does not provide a Mac implementation of the module loader.

Mandy-MacOS instead has a distinct C++ host entry point in
`host/src/main.cpp`. That file owns host startup and command-line policy, uses
AppKit/CoreFoundation and Mach VM APIs, and coordinates the guest image,
window, shims, tracing, and runtime subsystems. Its guest address-range
reservation and release are host-OS responsibilities; they should not be
reproduced by simply exposing the existing Rust `GuestAddressSpace` as if its
ordinary `Vec<u8>` buffers were real guest mappings.

This comparison changes the implementation sequence:

1. Keep `victory-pe`, image parsing, import inventory, and synthetic mapping
   portable and platform-independent.
2. Introduce a macOS-specific host-memory backend behind a narrow interface;
   keep the existing byte-backed `GuestAddressSpace` as the deterministic test
   backend. The interface must distinguish guest virtual addresses from host
   pointers and must make mapping, protection changes, and unmapping explicit.
3. Add a process/module registry that owns image mappings and their lifetime;
   stacks and future TLS allocations must use the same address-space owner.
4. Only after the memory backend exists, add a macOS module loader and a real
   guest-call transition. Do not route x86-64 guest calls directly to ARM64
   host function pointers.
5. Treat Mandy-MacOS's C++ shims as behavioural references, not a drop-in Rust
   implementation. Port only narrow interfaces after license review and add
   synthetic contract tests for each one.

The local Mac checkout currently has G6Recomp initialized at its pinned SHA,
while the Mandy and Mandy-MacOS submodules remain uninitialized. A recursive
submodule update stalled during the Mandy clone; no submodule pin was changed.

## Owned guest-image mappings

The portable loader now gives a mapped PE image an explicit ownership handle.
`GuestAddressSpace::map_owned_regions` commits the headers and independently
protected sections as one atomic group; `unmap_mapping` removes only regions
owned by that handle. A module can therefore unload without accidentally
removing a stack or another module mapped in a gap between its PE sections.
Handles use globally unique monotonic identities for newly created mappings,
including when address-space snapshots are cloned. A clone preserves handles
for mappings it copied, while handles for mappings absent from that address
space are rejected. Stale handles remain invalid after a guest virtual address
is reused.

`GuestImage::map_into_owned` is the preferred mapping API when a caller needs
a later unload operation. The older `map_into` API remains for callers that
need persistent mappings but do not retain an unload handle. This is still a
byte-backed address-space model: ownership and permissions are validated, but
the implementation does not reserve OS virtual pages or execute guest code.

Range-based unmapping refuses to split an owned mapping; callers must use
its handle so the complete module is removed as one unit. The regression suite
covers atomic failure, independent neighboring mappings, stale and cross-clone
handle rejection, range-unmap protection, and image unload while preserving a
stack mapping.

## Guest process module registry

`victory-loader::GuestModuleRegistry` now owns the process-local inventory of
registered guest images. Registration maps a `GuestImage` through its owned
mapping handle and records a stable module ID, display name, guest base,
image size, optional guest entry-point address, and a deterministic
inventory of normal and delay-load PE dependencies. The entry point is metadata
only and is never invoked by the registry; dependency names are recorded, not
resolved or loaded. Module names are unique case-insensitively. A mapping
conflict leaves both the address space and registry unchanged.

Unloading resolves the module ID, removes the complete owned image mapping, and
then removes the registry entry. If the mapping handle is stale or is not
present in the supplied address-space snapshot, the registry entry is retained
for diagnosis. Lookups are available by module ID, case-insensitive name, and
guest base; iteration is deterministic by module ID.

This is a metadata and byte-backed mapping lifecycle only. It does not yet
implement PE dependency ordering, import resolution policy, TLS initialization,
module entry-point calls, thread notifications, or real OS-backed guest pages.
Those remain separate runtime milestones. The tests use a synthetic PE fixture
and verify duplicate-name rejection, failed-registration rollback, and unload
without disturbing a neighboring stack mapping.


## Guest module dependency planning

The module registry now produces a deterministic eager-load plan from its
registered module inventory. Registered normal imports become dependency edges,
so a dependency is ordered before the module that imports it. The planner
reports missing normal imports explicitly and keeps delay-load imports out of
the eager graph. Any eager importer that depends directly or transitively
on a module with a missing dependency is also blocked, while unrelated modules
remain schedulable. Independent modules are ordered by stable module ID.

Modules that remain after topological scheduling are reported separately as
blocked by dependency cycles, including downstream importers that depend on a
cyclic module; they are not silently appended to the load order.
The planner does not load modules, resolve imports, decide whether an absent
module should be supplied by HLE, or execute any guest code. Those decisions
belong to the future loader and import-dispatch layers. Synthetic unit tests
cover dependency ordering, missing imports, delay-load exclusion, and cycles.


The dependency planner also accepts an explicit list of HLE-provided module
names. Matching is case-insensitive, and only names supplied by the caller are
treated as externally provided; unknown imports are never guessed to be system
services. The plan reports these separately in `externally_provided`. This is
an explicit dependency-graph declaration only: it does not implement an HLE
service, create a guest module, resolve an import address, or make a module
executable. The default planner supplies no external names, so all absent
eager imports remain unresolved and block their importers.

## Typed import binding inventory

The loader now has a separate, non-executing import inventory planner. Given an
image's parsed imports, a caller-supplied inventory of registered guest-module
exports, and explicit HLE module/export declarations, it classifies each IAT
request as a matching guest export, an explicitly declared HLE export, or
unresolved. Name imports are matched by exact symbol name (the PE hint is not
treated as identity); ordinal imports are matched by ordinal. DLL and module
names are compared case-insensitively.

Delay-load imports remain individually marked as delay-load records rather
than being folded into the eager dependency graph. They still receive a
provider candidate when an exact declared export is available, but this
inventory does not perform delay-load resolution or patch their IAT slots.
Forwarded exports, ambiguous duplicate module/export matches, and absent
symbols remain unresolved until a dedicated forwarder/resolution policy exists.
A registered guest DLL with a missing symbol does not silently fall through
to an HLE module of the same name.

The planner reports guest export RVAs and guest module IDs, never host function
pointers. HLE matches identify only declarations; they do not imply a callable
guest ABI thunk exists. This layer does not load modules, mutate image bytes,
write IAT slots, create bridge thunks, invoke guest code, or declare an image
safe to start. The current caller supplies the guest export inventory; wiring
that inventory directly into GuestModuleRegistry is a later integration
step. Synthetic unit tests cover case-insensitive module matching, named
exports independent of hint values, ordinal exports, explicit HLE declarations,
and conservative handling of forwarded, missing, and ambiguous exports.

The module registry now retains each registered image's parsed export table
alongside its owned mapping. `export_inventory()` provides a snapshot of those
exports as guest-relative metadata, and `plan_imports_for_image()` classifies
an image's imports directly against the registry plus caller-supplied explicit
HLE declarations. This removes the need for callers to manually reconstruct
the title-module export list. The operation remains read-only: it does not
write IAT slots, create guest-callable thunks, or invoke any service. Registry
exports are discarded with the module when it is unloaded.

A registry-level regression now exercises the full metadata path: a synthetic
provider image is registered with an export, a second image imports that
symbol, and the registry-backed plan reports the provider's module ID and
guest RVA. The test also unloads the provider and verifies that the export
inventory disappears and the import becomes unresolved, while an independent
explicit HLE import remains classified. No image bytes or IAT slots are changed.

Ordinal matching accounts for legal export aliases: multiple named records
for one ordinal are accepted when they all identify the same non-forwarded
RVA. Conflicting or forwarded targets remain unresolved.


## Checked guest call-target candidates

The registry can now turn a classified import plan into a separate target
candidate inventory. For a title export, it combines the registered module's
guest base with the export RVA using checked arithmetic, verifies that the
result remains inside the image, and requires the address to lie in an
executable region owned by that exact module mapping. HLE candidates retain
the exact declared module and symbol identity; unresolved imports remain
unresolved. The result preserves importer, IAT slot, and delay-load metadata.

The address type is explicitly a guest virtual address, not a host pointer.
The execute bit is still permission metadata over ordinary host byte buffers;
it does not create executable host pages or make guest bytes callable. This
stage does not write IAT entries, create callable thunks, invoke HLE services,
or perform an ARM64-to-x86-64 transition. Synthetic tests cover valid code
exports, HLE identity preservation, out-of-range RVAs, non-executable targets,
and stale mappings after unload.
