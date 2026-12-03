# Apple silicon port status

The repository now has a native Apple silicon build workflow at
[.github/workflows/build.yml](../../.github/workflows/%EF%A3%BFbuild.yml).
It runs on a real Apple silicon GitHub-hosted macOS runner, verifies the host
architecture, builds the `aarch64-apple-darwin` CLI, and publishes a staging
artifact. A production artifact is built from pushes to `main`.

This is a native macOS **CLI build**, not yet a native macOS game runtime or
`.app` bundle. The first native launcher preflight is documented in [native-launcher.md](native-launcher.md); it validates the runtime profile and probes Metal, but correctly keeps guest launch blocked. The guest image mapper and synthetic CPU execution test do not
run a title. `victory run --execute` is not yet a working native macOS
execution path. The remaining work is guest x86-64-to-ARM64 execution, Xbox
system-service implementations, guest-call ABI bridges, and full Metal
translation/presentation.


The external implementation comparison and integration sequence are tracked in [external-runtime-integration.md](external-runtime-integration.md). The pinned Mandy Mac repository is the primary native-host/Metal reference; Mandy's portable crates and G6Recomp are comparative references, not drop-in game files or a ready-made Mac runtime.

The Mac is the host platform. Xbox executable formats and the guest's x86-64
calling convention remain part of the compatibility target; those guest
interfaces are not Windows host dependencies. The Mac workflow does not
install Windows, invoke Wine, or build a Windows executable.

## Check the loader on a Mac

From the repository's `source` directory, with Rust installed:

```sh
uname -m  # arm64 on an Apple silicon shell running natively
cargo test --locked -p victory-loader --lib guest_image::tests
cargo test --locked -p victory-loader --lib guest_cpu::tests
cargo run --locked -p victory -- map-guest /path/to/title.exe
```

`map-guest` reports the mapped size, guest base, entry address, and how many
addresses it adjusted. It maps at the preferred base by default. To check
rebasing, pass `--base` with a different 64 KiB-aligned address (decimal or
`0x`-prefixed hex). Rebasing requires a usable relocation directory. The
command does not execute the file, link imports, initialize TLS, or write
anything to the game directory. The tests generate their own PE images;
no title files are needed for CI.

The CPU test lowers a synthetic x86-64 function containing `mov`, `add`,
`sub`, and `ret`, then checks that the emitted ARM64 code returns 43 on Apple
silicon. It doesn't load user-provided code into the JIT. It covers one
register and no guest memory, stack, flags, function calls or interop.

### Portable import-binding primitive

`GuestImage::bind_imports` is now available on non-Windows hosts. It asks the
existing `ImportResolver` for regular and delay-load imports, writes only
resolved host bridge addresses into checked 8-byte IAT slots, and reports
missing symbols with their DLL names. It validates all resolved slots before
writing any of them, including rejecting duplicate, misaligned, out-of-range,
and null-address results. Synthetic tests cover HLE/host/title provenance,
delay-load entries, unresolved imports, and no-partial-write behavior.

This is a loader primitive, not a complete module loader: unresolved entries
are deliberately left untouched, and callers must not start an image while
the report contains missing imports. It does not create executable memory,
generate missing-import thunks, apply macOS calling-convention bridges, run
TLS callbacks, or invoke an entry point. The current command-line mapper does
not call this API yet.

## From loader to gameplay

1. Run a synthetic x86-64 guest through an arm64 execution backend. Cover
   memory, calls and returns, condition flags, thread state, and the vector
   instructions needed by the title. Unsupported instructions must stop with
   a useful error rather than silently producing incorrect results.
2. Bind imports through an Xbox-to-macOS runtime. Verify TLS, threads, clocks,
   file mounts, and input/audio with synthetic programs before running the title.
3. Render real replayed workloads in Metal, with shader and resource conversion,
   then wire the backend into guest execution and confirm correct gameplay.
4. Measure sustained **presented gameplay frames** on a named Mac chip at a
   recorded resolution and settings. Start without ray tracing. Capture a
   repeatable busy scene after warm-up, logging CPU/GPU frame times, presented
   frame intervals, and slow frames. The 60 FPS budget is **16.67 ms per frame**;
   changing the title's FPS cap does not establish that this budget is met.
## Native import-call ABI boundary

The requirements for calling imported APIs from translated guest code are
specified in [native-call-bridge.md](native-call-bridge.md). In particular,
IAT addresses must be guest-callable targets; a raw ARM64 host function pointer
is not an x86-64-to-ARM64 ABI bridge. No such trampoline or callback dispatcher
is implemented yet.

### Data-only scalar guest-call layout

`victory-loader::guest_abi` now has a tested Xbox x64 scalar argument
layout model: positional integer and f64 registers, the 32-byte home area,
stack arguments after position four, and 16-byte outgoing stack-allocation
rounding. It also describes scalar return placement (RAX for integer values,
XMM0 for f64 bit patterns) and validates the address layout for a caller RSP,
return-address slot, home area, and first stack argument. The register-state
model also snapshots and restores Xbox x64 nonvolatile GPRs (RBX, RBP,
RSI, RDI, RSP, R12-R15) and XMM6-XMM15 while leaving volatile registers,
RIP, and RFLAGS untouched. These are data-only models: they do not allocate
or access a guest stack, capture a live CPU context, call host functions,
execute guest calls, or provide an ARM64 bridge. A synthetic call-transition
model now records a callee entry and return continuation, restoring the
nonvolatile subset while retaining modeled RAX/XMM0 return values. It still
does not execute guest CALL/RET. A bounded GuestStack byte buffer now writes
the outgoing home area and stack arguments, places a synthetic return address,
and models the RET pop with range and alignment checks. It is not yet connected
to a process-wide guest address space or CPU dispatcher. See
[native-call-bridge.md](native-call-bridge.md) for the exact limits.

### Checked guest-image memory access

`GuestImage::read_guest` and `write_guest` now translate a guest virtual
address into the mapped image buffer only after checking the base, offset,
length overflow, and end boundary. Synthetic tests cover valid reads/writes,
zero-length access at the end, and out-of-range addresses. This is not yet a
process-wide guest address space: it has no region allocator, guard pages,
per-section read/write/execute permissions, or pointer relocation outside the
image. The backing buffer remains ordinary non-executable data.


### Standalone guest address-space model

A portable `GuestAddressSpace` now maps non-overlapping guest-memory regions
with explicit read/write/execute metadata. Reads and writes validate that the
entire range is inside one mapped region and that its permission allows the
operation. Mapping checks overlap, empty ranges, address overflow, and
writable-executable combinations. The execute bit is metadata only; storage
remains ordinary host memory. This is not yet integrated with GuestImage or
GuestStack and does not provide OS page protections, executable memory,
guard pages, or instruction dispatch. Four synthetic tests cover the model.


The bounded GuestStack is now backed by GuestAddressSpace rather than a
separate byte vector. Its stack region is mapped read/write, and call-frame
writes and return-address reads use the same checked region access methods.
GuestImage remains on its own backing buffer, so process-wide image/stack
unification is not yet complete.


GuestImage now has an explicit `map_into` path that copies its headers and
individual PE sections into GuestAddressSpace. Headers are read-only and
section permissions come from PE characteristics; gaps remain unmapped and
writable-executable sections are rejected. The operation is transactional.
The original GuestImage buffer remains separate. Loader writes and resolved
import slots are tracked as sorted, coalesced dirty spans; the explicit
`sync_into` operation transactionally publishes only those spans into the
copied address space, preserving unrelated guest writes and the original
section permissions. This is still a copy-and-publish model, not shared
backing memory.
