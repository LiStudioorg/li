> English | [中文](ROADMAP.zh.md)

# Roadmap

## M1 (done): Minimal usable native compiler
Lexer/parser/types/ownership, LIR, AMD64/AArch64 native backends, CLI, and test framework.

## M2 (done): Native backend and language increments
x86-64 ELF64 backend, unified object layer, LIR optimizer, `const`, `enum/match`, `&mut`, `impl`, branch-sensitive moves, official libraries, target registry, full native runtime and a fully native end-to-end pipeline.

## M3 (in progress): Self-hosting
- [x] li lexer/parser/LASM emitter differential against the seed
- [x] Multi-module package mode, f64/array indexing/built-in primitive emitter coverage
- [x] Native x86-64 ELF stage1 built from `compiler/li-front` and passing lexer differential samples
- [ ] Native x86-64 code emitter in li-front so stage1 can emit stage2
- [ ] stage2/stage3 native self-host artifacts hash-identical (`scripts/selfhost_check.py`)

## M4 (planned): Multi-target and ecosystem
- Native backends for aggregates/f64/structs on more registered targets
- Package manager, standard-library docs site (bilingual), generics/traits/closures/payload enums
- Reproducible builds, SBOM, signed releases
