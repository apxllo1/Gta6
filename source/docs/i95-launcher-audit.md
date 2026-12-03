# i95 launcher audit

**Upstream:** [DesignWithTommy/i95-GTA6-PC-Launcher](https://github.com/DesignWithTommy/i95-GTA6-PC-Launcher)  
**Pinned revision:** `17d9fb9608edf465a88666f0201d2f27da1b7b89`  
**Local reference:** `third_party/i95-launcher` (Git submodule)  
**License:** GPL-3.0-or-later; see the submodule's `LICENSE` and preserve its notices.  
**Status:** upstream marks the project no longer maintained. This pin is a research snapshot, not a dependency or runtime.

## What it is — and is not

i95 is a Windows launcher/orchestrator for independently developed Xbox Series compatibility projects. Its own README says it does not include game files, keys, or protection bypasses. It is not an Xbox runtime, a macOS port, or a source of the game's executable/assets. The launcher itself is Windows-specific: its manifest depends on `windows` / `windows-sys`, Win32 UI/system APIs, Windows resource compilation, PowerShell setup commands, and Direct3D 12/DXGI assumptions.

Do not build i95 as part of this project, transplant its Windows launcher, or add Windows host dependencies to the macOS target. The submodule is retained only as an auditable reference. Do not import, download, stage, or commit proprietary game files or executable payloads; use synthetic fixtures for tests.

## Useful engineering patterns to adapt independently

1. **Pinned provenance:** runtime entries name an upstream repository and exact commit. Preserve immutable source provenance and each upstream project's own license.
2. **Declarative runtime manifests:** `I95.toml` separates identity, build inputs, watched paths, run arguments, environment, options, and presets. A future native host can define a small typed, platform-neutral manifest, with a separate macOS implementation and strict validation. Do not copy Windows command lines or executable paths.
3. **Source-only policy:** `WATCH-EXCLUDED.txt` records repositories rejected for prebuilt executables/DLLs, opaque archives, or suspicious download patterns. Adapt this as a source-provenance and artifact policy; it is not a mechanism for acquiring game content.
4. **Preflight and diagnostics:** the launcher checks host capabilities before starting, distinguishes build/prewarm/run stages, tracks progress, and writes local crash summaries. Reimplement these ideas with macOS-native capability checks, structured events, and privacy-safe logs.
5. **Cache and storage ownership:** the launcher distinguishes its own build/cache/log folders from user data and protects save folders from cleanup. A native host should similarly use explicit app-owned directories and never offer unrelated user data for deletion.
6. **User consent:** optional tool/setup downloads are presented for confirmation. Keep downloads explicit, pinned, verifiable, and license-aware.

## Data that must not be copied as runtime configuration

The upstream catalog is heavily Windows-oriented. It contains `.exe` output paths, PowerShell setup steps, D3D12/DXGI/Agility assumptions, Windows environment variables, and GPU-specific settings for unrelated host architectures. Treat it as research metadata only. Re-derive any useful concepts for the native Apple Silicon/Metal host rather than importing these values.

The standings and watchlist are author-reported research, not verified compatibility claims. The README explicitly says the project is no longer maintained, so do not treat its catalog as current or authoritative.

## Integration decision

Keep the submodule pinned and out of Cargo workspaces, build scripts, CI dependencies, and release packaging. No i95 code is copied into the runtime. Any future adaptation must be independently implemented for macOS and reviewed against the upstream GPL-3.0-or-later terms before code is reused.
