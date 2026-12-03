# Native macOS launcher foundation

## Purpose

The i95 launcher audit identified useful workflow patterns: a declarative
manifest, host preflight, staged progress, and clear separation between
runtime-owned cache and user-owned data. This project now has the first
platform-neutral piece of that design in `victory-core::launcher`.

The example profile is
[`source/launcher/native-macos.example.toml`](../launcher/native-macos.example.toml).
It describes the intended host (Apple Silicon macOS + Metal) and guest
(Xbox Series x86-64) without containing a game path, download URL, executable,
or other payload reference.

## Validate the profile

From `source/`:

```sh
cargo run --locked -p victory -- launcher-check launcher/native-macos.example.toml
```

The command parses a strict, versioned TOML schema, rejects unknown fields,
and compares the requested host OS/architecture with the current process
target. On Apple Silicon macOS it also creates the real Metal backend, which
acquires the system default Metal device and command queue. This verifies basic
Metal availability, not device-family requirements or rendering correctness.

## Current launch gate

The preflight deliberately reports launch as blocked. The following are
still missing from the native execution path:

1. Metal device discovery and capability validation.
2. An ARM64 guest execution dispatcher connected to a native process lifecycle.
3. Xbox HLE services and the D3D12.X-to-Metal backend integrated for native launch.

The module also defines stable stage names for a future progress stream:
manifest validation, host check, runtime preparation, Metal initialization,
and guest start. These are vocabulary/data structures only; no installer,
downloader, title-file staging, or guest execution is implemented.

## Safety and ownership boundaries

- The manifest is runtime metadata, not a game-content manifest.
- No title executable, proprietary asset, key, or extracted payload is fetched,
  copied, or committed by this workflow.
- Future runtime installation must use pinned, license-reviewed source
  dependencies and explicit user consent for any optional tool installation.
- Cache and logs must remain in app-owned locations; persistent user data must
  never be included in a cache-clean operation.
- The macOS launcher must never fall back to Wine, CrossOver, a VM, or a
  Windows-host process.

## Next implementation gate

Add a native macOS host capability provider that actually queries Metal
devices and reports device family, feature sets, and required capabilities.
Then connect the launcher stage stream to the host app lifecycle. Keep
`StartGuest` unavailable until the ARM64 guest dispatcher, Xbox service
providers, and Metal backend have passed synthetic integration tests.
