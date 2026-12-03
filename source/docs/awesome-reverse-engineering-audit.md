# Audit of the awesome GTA VI reverse-engineering index

Reviewed 2026-12-02: https://github.com/Ahmet-Dedeler/awesome-gta6-reverse-engineering

## What this index is

The repository is a curated directory of tools and research, not a game-file
repository. Its entries cover archive and media format readers, GPU texture
codecs, RDNA2 shader tools, Xbox compatibility layers, and Apple Silicon
experiments. Some listed projects explicitly expect separately owned game
files or refer to leaked executables. This project does not use those files,
keys, dumps, or extracted assets. We use only generic hardware documentation,
synthetic test data, and source code whose license permits the intended use.

## Adopted immediately: generic RDNA2 instruction test oracle

The index points to
https://github.com/wifi-revenge/rdna-isa-ref. At the reviewed revision
89641b64d2b27be3457e41a44f2f97d71e36c71a, it contains:

- An LLVM 18.1.3-generated corpus of 2,981 GFX10.1/GFX10.3 instructions.
- 145 independently assembled hard cases covering instruction-length edge
  cases such as literals, DPP, SDWA, and MIMG NSA words.
- A dependency-free no_std reference decoder and a table comparison tool.
- Dual MIT/Apache-2.0 licensing; this repository retains the MIT notice for
  the test corpus copied into victory-shader/tests/fixtures/.

We have adopted only the generic instruction-byte corpora, not the upstream
decoder implementation. victory-shader::gfx10 now has differential tests
for encoding, opcode, instruction length, and GFX10.3 mnemonic names, plus a
separate test for independently assembled instruction-length edge cases.
These tests exercise synthetic ISA samples and do not read game shader files.

The oracle is deliberately not treated as a semantic validator: its own README
states that operand fields and instruction semantics are outside its scope,
and that the mnemonic check in the LLVM-generated corpus is not independent
of the generated tables. The independent hard-case corpus helps cover the
length-sensitive cases. We still need semantic tests for our operand decoder,
control-flow walker, and translator.

## Other useful entries and decisions

| Index entry | Potential value | Decision |
|---|---|---|
| rdna2-dis | Cross-platform GFX10.3 disassembler checked against LLVM | Compare output and edge cases with our victory-shader::gfx10; do not replace our operand/control-flow implementation blindly. |
| bcpack-rs | MIT/Apache block-compression decoder | Consider only for a future generic codec module with synthetic block fixtures; not needed for the current guest loader or CPU path. |
| Xenora | Rust PE loader, synthetic guest execution, and Metal shader research | Useful architectural comparison for guest/Metal boundaries; its listed status is synthetic programs and shaders, not commercial-title support. |
| Mandy-MacOS | Native AppKit/Mach host and Metal presentation | Already pinned as the main native-host reference in external-runtime-integration.md; compare host memory ownership and presentation, not game-specific content. |
| BareMetalVI, native-victory-macos, gta6-native-macos-metal-rust | Native ARM64/Metal experiments | Track as research references only; verify current source availability, exact license, and reproducibility before considering any code reuse. |
| 6stars | Swift/Metal world-renderer architecture | Useful for understanding a native Metal scene/viewer, but it is not a guest CPU or Xbox services implementation. |
| MacBox GDK | Direct Metal backend and Apple Silicon tuning | Its listed execution path still uses CrossOver/Rosetta; it does not meet our no-Wine/no-CrossOver host requirement. |

## Implementation consequences

1. Keep the native Mac host and guest compatibility layers separate.
2. Use the new generic RDNA2 corpus as a regression gate for instruction
   boundaries and opcode identification.
3. Extend coverage to operands, register classes, literal handling, memory
   operations, branches, and shader control flow with synthetic fixtures.
4. Compare the rdna2-dis output and LLVM's AMDGPU disassembler before
   changing opcode tables or instruction formatting.
5. Evaluate bcpack-rs only when a standalone, licensed codec component is
   actually needed; do not add it as a runtime dependency pre-emptively.
6. Do not add archive extractors, key material, leaked executable handling, or
   proprietary game assets to this native runtime project.

## Limitations and legal hygiene

The index reports many project statuses and performance numbers as author or
maintainer claims. Treat them as leads, not verified results. Several entries
have different licenses, missing license files, or histories affected by
takedowns. Review the exact repository revision and file-level notices before
reusing code. This audit does not make a blanket license claim about every
entry in the index.

[executed on device: Alexanders-MacBook-Neo.local (4dba8ff6-9820-4fda-8d0b-bda95aec499d)]