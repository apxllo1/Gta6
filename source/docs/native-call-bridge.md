# Native guest-to-host call boundary

## Status

This document defines the contract required before a portable guest image can
call runtime imports on Apple silicon. It is an interface and implementation
plan, **not an implemented ARM64 call bridge**.

The portable ImportResolver currently returns an address and a provenance
(Hle, Host, or Title). GuestImage::bind_imports validates IAT slot locations
and writes those addresses into its byte buffer. It does not check the machine
code at an address, establish an ABI adapter, allocate executable memory, or
call the target.

## The critical distinction

An IAT address is a *guest-callable target*, not merely a pointer to a host
function. A translated x86-64 call cannot safely jump directly to an arbitrary
ARM64 C/Rust function pointer. The bridge must adapt the guest call state to
the native platform ABI and return the result to the translated guest state.

The current Windows implementation can bind host exports because its runtime
executes the original x86-64 code using the Windows x64 ABI. That does not
establish an equivalent path on macOS. The victory-hle host pass-through
module deliberately resolves no host exports on non-Windows platforms today.
Its console HLE registry is a separate source of implementations; it also
needs an explicitly supported guest-call entry convention before being
invoked by an ARM64 translator.

## Required call contract

A native bridge must define and test, rather than assume:

- guest argument placement, including integer and floating-point/vector
  registers and stack-passed arguments;
- guest return-value placement for integer, floating-point, vector, and
  aggregate results;
- guest stack alignment, shadow/home space, stack arguments, and return
  address handling;
- caller- and callee-preserved guest registers, including vector state;
- x86-64 flags and direction state where observable across a call;
- ARM64 host register preservation and platform-reserved registers;
- variadic calls, callbacks from host code into guest code, and re-entrancy;
- exception/unwind behavior and thread-local state;
- pointer-width, guest-memory validation, and any required structure
  marshalling.

The bridge must not silently treat a guest pointer as a host pointer. Guest
memory access must go through the guest address-space translation and
validation layer. Host callbacks must re-enter through a defined guest
dispatcher rather than jumping to an untranslated guest address.

## Proposed implementation stages

1. **Specify a narrow call ABI.** Start with a small set of fixed signatures
   and explicit argument/result types. Do not claim general Windows x64 ABI
   support from a few scalar tests.
2. **Add a guest-call target abstraction.** Distinguish a native host function
   from a guest-callable trampoline in the resolver/runtime interfaces.
   Only the execution backend should create or register trampoline addresses.
3. **Build a non-executable test dispatcher first.** Test register/stack
   marshalling as data, including preserved-register rules and invalid guest
   pointers, without calling arbitrary addresses.
4. **Add the ARM64 trampoline backend.** Establish executable-memory
   permissions, instruction-cache synchronization, lifetime/ownership, and
   safe teardown only after the dispatcher contract is covered.
5. **Test callbacks and failure paths.** Exercise re-entry, missing imports,
   unsupported signatures, and host errors with synthetic functions.
6. **Integrate HLE selectively.** Port one well-understood API at a time and
   keep host pass-through disabled until a macOS implementation explicitly
   supplies the bridge contract.

## Acceptance criteria

A bridge milestone is not complete until synthetic tests demonstrate correct
argument and result marshalling, stack alignment, preserved registers, guest
memory bounds checks, callback re-entry, and deterministic rejection of
unsupported signatures. Tests must run on Apple silicon CI. The existing
single-register guest_cpu::lower_leaf test is not evidence of call ABI support.

## Current project boundary

- GuestImage::bind_imports is a portable IAT data-patching primitive;
- ImportResolver returns addresses but does not itself adapt calling
  conventions;
- the non-Windows victory-hle host resolver returns no host addresses;
- no ARM64 import trampoline, guest callback dispatcher, or general guest
  function-call ABI is implemented;
- the game title is not runnable through this path.

## Implemented data-only milestone

`victory-loader::guest_abi::marshal_windows_x64` now models a deliberately
narrow scalar subset without executing a call:

- the first four argument positions use RCX/RDX/R8/R9 for integer values or
  XMM0-XMM3 for f64 bit patterns, preserving each argument's original slot;
- arguments in positions five and later use eight-byte little-endian slots
  after the 32-byte home area;
- the outgoing allocation is rounded to a 16-byte multiple;
- the accepted argument list is capped at 64 values.

Four argument-frame tests cover mixed integer/f64 positions, stack arguments,
stack allocation alignment, and rejection beyond the argument cap. Three
additional tests cover scalar return-register placement (integer in RAX, f64
bits in XMM0), caller/callee stack address layout, and invalid or overflowing
stack addresses. GuestStackLayout requires a 16-byte-aligned caller RSP before
CALL, describes the return-address slot at caller RSP minus eight, locates the
32-byte home area, and identifies the fifth argument at caller RSP plus 32.

The register-state model now stores all sixteen x86-64 GPRs, all sixteen
128-bit XMM register values, RIP, and RFLAGS as ordinary data. Its
nonvolatile snapshot captures RBX, RBP, RSI, RDI, RSP, R12-R15, and XMM6-XMM15;
restoration changes only that preserved subset, leaving volatile registers,
RIP, and RFLAGS untouched. Two tests exercise restoration and confirm volatile
state is not overwritten. AVX upper-vector state is not represented.

GuestCallTransition combines the stack layout and register snapshot into a
synthetic call lifecycle. It can represent entering a callee by changing the
modeled RIP/RSP, then represent returning by restoring nonvolatile registers,
the caller RSP, and the recorded continuation address. A test confirms that
volatile RAX/XMM0 return values survive this modeled return. This transition
does not execute instructions.

GuestStack is now backed by GuestAddressSpace. Construction maps one zero-filled,
read/write stack region; stack reads and writes use the shared region lookup,
bounds, and permission checks. Call setup validates both frame and return
address ranges before writing either, then records the callee-entry RSP. Return
reads the stored address through GuestAddressSpace and advances RSP. The stack
is still one region and is not connected to a CPU dispatcher or OS guard pages.

This remains a deliberately incomplete Windows x64 ABI model. It does not
model f32 argument classification, vectors or aggregates as arguments/results,
variadic metadata, actual RSP setup, writing a return address, executing a
callee, guest pointers, callbacks, or ARM64 host adaptation. The register-state and call-transition types manipulate data only and do not
capture a live CPU context or execute guest calls. GuestStack now uses GuestAddressSpace for its bounded read/write storage.
GuestImage can copy its headers and PE sections into GuestAddressSpace with section-derived permissions; its original mapped buffer remains separate from the copied regions. Loader-side writes and import patches are tracked as sorted, coalesced dirty spans; sync_into stages publication atomically and copies only those spans, preserving unrelated guest writes. No executable code is generated and no host function is called.


## Standalone guest address-space model

`victory-loader::guest_memory::GuestAddressSpace` now stores explicitly
mapped, non-overlapping guest regions in address order. Regions can be
zero-filled or initialized from owned bytes and carry read, write, and execute
metadata. Reads and writes must fit wholly inside one mapped region and pass
the corresponding permission check. Mapping rejects empty regions, address
overflow, overlap, permissionless regions, and writable-executable regions.
Adjacent regions are allowed; a single access cannot span two regions.

The execute flag is descriptive metadata only. The implementation uses
ordinary host byte vectors and does not allocate executable memory, establish
OS page protections, implement guard pages or demand paging, or dispatch
instructions. GuestStack uses this abstraction for its backing storage. GuestImage can copy its mapped headers and sections into it with PE-derived permissions, while retaining its original image buffer. Four address-space tests cover permissions, mapping order, adjacency/overlap, bounds, cross-region access, and overflow.


### GuestStack address-space integration

The stack no longer owns a second byte buffer. It creates a GuestAddressSpace
and maps its complete bounded range as read/write memory. Stack reads,
writes, call-frame placement, and return-address retrieval now pass through
GuestAddressSpace permission and bounds validation. Call setup checks both
write ranges before changing stack contents or RSP. This is still a single stack mapping; GuestImage section regions can now be copied into the same address-space abstraction.


### PE image section mapping

`GuestImage::map_into` stages a copy of the mapped PE headers and sections
inside a GuestAddressSpace. Headers become read-only; section permissions are
derived from the PE read/write/execute characteristics. Unmapped image gaps
remain unmapped. Writable-executable sections are rejected. Mapping is
transactional: a conflict or invalid section leaves the destination address
space unchanged. Synthetic tests cover the fixture's executable .text section,
writable .bss section, inaccessible gaps, and atomic rejection.

This is a copy into the address space, not shared backing storage. Import
binding and GuestImage::write_guest still operate on the GuestImage's own
buffer and record dirty byte ranges. Callers may bind imports before map_into,
or call GuestImage::sync_into after later loader-side patches. sync_into copies
only those dirty ranges, preserving unrelated guest-memory changes. Each range
must fit inside one already-mapped region; updates are staged atomically and
can patch read-only guest regions because this is a host-side loader operation,
not a guest write. The execute permission remains metadata only and does not
execute code or change host page protections.


### Shared image-and-stack address space

GuestStack exposes read-only and mutable borrows of its backing
GuestAddressSpace. A caller can therefore map a GuestImage into the stack's
existing address space rather than creating a second one. The synthetic
integration test maps the image's header/.text/.bss regions beside the stack,
then writes a call frame whose return address points at the image entry RVA.
The GuestImage still retains its own source buffer; map_into copies the current
bytes and later changes to that source buffer are not automatically synchronized.
