# Apple silicon port status

The macOS port has a guest image mapper and a synthetic CPU execution test.
**Neither runs the title.** `victory run --execute` still requires the existing
Windows runtime. On Apple silicon the port needs to translate the title's
x86-64 instructions before it can run them.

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