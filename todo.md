# todo.md · li Engineering TODO

> Scope: pure-native compiler, bilingual docs/comments, official website, GitHub Pages. Last updated: 2026-12-27.

## P0 · Pure-Native Migration

- [x] Remove the legacy non-native execution engine and all related modules, target files, commands, tests, scripts and diff tools.
- [x] Native `li run` / `li test` take over: compile to x86-64 ELF and execute as child process, with exit code and stderr behavior preserved.
- [x] `li caps` exposes exactly 2 native backends (`x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`); both are native ELF64/Mach-O backends.
- [x] x86-64 backend complete: f64, strings + methods, arrays, structs, `__env`, syscall-backed fs/time/TCP builtins, >6 args via stack up to 64.
- [x] Rust integration tests rewritten for native paths: 15 integration + 5 unit tests pass.
- [x] Scripts rewritten for native: `bootstrap_chain.sh`, `selfhost_check.py`, `make_fire_package.sh`, `diff_backends.py`, `bench.py`, `run_negative_tests.py`, `gen_targets.py`, `run_all_tests.sh`.
- [x] Native stage1 ELF archived at `bootstrap/stage1/li-front.stage1.x86_64`; tokens differential with seed passes.
- [x] Code comments bilingual (Chinese original + `EN:` translation) across compiler, stdlib, li-front, examples, tests.
- [x] All repository docs bilingual (English default + `.zh.md`).
- [x] Website bilingual (English default `/`, Chinese `/zh/`, `/docs/`, `/zh/docs/`) updated to pure-native content and built successfully.
- [ ] Add native x86-64 ELF emitter to `compiler/li-front` (currently emits LASM only).
- [ ] Native stage1 compiles li-front to native stage2; stage2 compiles itself to stage3; stage2/stage3 hashes equal.
- [ ] Switch distribution/fire package default to native stage2; seed retirement.

## P1 · Website / GitHub Pages

- [x] `website/` Next.js App Router + TypeScript, `output: 'export'`.
- [x] English `/`, Chinese `/zh/`; language switch in header; docs sections 1–8 in both languages.
- [x] `.github/workflows/pages.yml`: PR build check; `main`/manual deploy via `actions/deploy-pages`.
- [ ] Confirm Pages workflow succeeds after merge and verify live English/Chinese/docs URLs.

## P2 · Optimizer and Performance Targets (not met yet)

- [ ] Check time ≤5s for large projects (content-hash cache).
- [ ] Compile time ≤5s for native stage2 self-compilation.
- [ ] Benchmarks beat C -O3 / Rust controls on same hardware/CI threshold.
- [ ] SSA IR + optimizer v2 (inlining, constant propagation, DCE, loop optimizations, bounds-check/escape/RC elimination).
- [ ] Native register allocator and codegen optimization (reduce stack slots, instruction selection, calling convention).
- [ ] Persistent content-hash cache for modules/AST/type-check results.
- [ ] Unified C -O3 / Rust / li benchmark suite wired into CI.

## P3 · Language and Backends (remaining)

- [ ] Payload enum variants (construction, patterns, extraction).
- [ ] `&mut self`, `&mut` parameter write-back, field/element mutable borrow.
- [ ] AArch64: f64, arrays, structs, string methods, `__env`; real Apple Silicon validation.
- [ ] More native targets: AArch64 Linux, Windows COFF/PE, RISC-V64, Wasm/WASI, Android/iOS/OpenHarmony, BSD/UEFI/bare-metal/RTOS.
- [ ] Generics with monomorphization, traits/static dispatch, closures, lifetimes/NLL, smart pointers.
- [ ] `targets.toml` pruning enforcement; `unsafe.toml` full CI consistency; structured test-count channel.
- [ ] Std-level libraries: collections, formatting, iterators, JSON/TOML, hashing.
- [ ] Package manager, `li fmt`, `li lint`, docs generator.
- [ ] GPU/NPU/DSP/FPGA and legacy/small architecture backends with verification fixtures.

## Known Issues

- [x] Native panic uses stderr + exit code 101 on both backends.
- [x] Rust warnings zero with `#![deny(warnings)]`.
- [x] Scalar deref `*`, range/array `for`, radix literals, enums/match, `&mut` local borrow, branch-sensitive moves, `impl` methods, `const` implemented.
- [ ] `for-in` moves array; borrowed iteration pending.
- [ ] `&mut` parameter write-back unsupported.
- [ ] `li test` stdout counting protocol still in use.
- [ ] AArch64 lacks aggregates/f64; `arm64_emu` coverage limited to emitted subset.
- [ ] Full native self-hosting (stage2/stage3) not closed.

> Handoff entry: [HANDOFF.md](HANDOFF.md). Every checked item is backed by tests or explicit verification; unchecked items are not claimed done.
