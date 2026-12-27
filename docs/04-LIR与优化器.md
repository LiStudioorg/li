> English | [中文](04-LIR与优化器.zh.md)

# 04 · LIR and Optimizer

## 1. LIR (`lir.rs`)

LIR is typed three-address code with virtual registers (VRegs), labels, and jumps. Each `LirFunc` has a canonical symbol `module::func` (e.g. `main::fib`, `ai::nn::softmax`). VRegs `0..params.len()` are parameters. `Ty` = `Unit | Bool | I64 | F64 | Str | Array(Box<Ty>) | Struct(String) | Ref(Box<Ty>)`.

### 1.1 Instructions

| Category | Instructions |
|---|---|
| Data | `Const`, `Copy`, `Bin{LBinOp}`, `Un{LUnOp}`, `Cast{i64<->f64}` |
| Calls | `Call{func,args}`, `Builtin{id,name,args}` |
| Arrays | `ArrNew`, `ArrLit`, `ArrGet`, `ArrSet`, `ArrLen`, `ArrPush`, `ArrPop`, `ArrClone` |
| Strings | `StrClone`, `StrLen`, `StrByte`, `StrSlice` |
| Structs | `StructNew{sty,fields}`, `FieldGet{sty,idx}`, `FieldSet{sty,idx}` |
| Control | `Label`, `Jump`, `JumpIfFalse`, `JumpIfTrue`, `Return`, `Nop` |

`LBinOp` covers integer/float/string arithmetic and comparisons, logical/bitwise ops, and shifts; `LUnOp`: `NegI/NegF/Not`.

## 2. Native Backends

LIR is consumed directly by both native backends:

- x86-64: `x86_64::compile_program` emits machine code + ELF64 object and runtime helpers; `elf_link` produces a static executable.
- AArch64: `aarch64::compile_program` emits assembly + Mach-O object; `macho_link` produces MH_EXECUTE, verified by `arm64_emu`.

Function-level object caching uses the same native path and stores native objects.

## 3. Optimizer v1 (`optimizer.rs`)

Enabled by default (`-O1`), disabled with `-O0`. Passes iterate per function until fixed point (max 8 rounds) and never change language semantics:

1. **Constant folding & basic-block constant propagation**: i64/bool/f64 operations, string concat, comparisons, logic; divisions/remainders and shifts with invalid constants are not folded.
2. **Algebraic simplification**: `x+0`, `x-0`, `0+x`, `x*1`, `x|0`, `x^0`, `x&-1`, shifts by 0, `x&&true`, `x||false`.
3. **Jump simplification**: remove jumps to next label, chain `Jump -> Label -> Jump`, collapse consecutive labels.
4. **Label reachability**: delete unreachable instructions and dead labels.
5. **DCE**: backward liveness on CFG until fixed point; pure unused instructions removed, trapping ops (division/remainder) kept.

`li build -v` prints `[优化] -O1: ...` statistics; tests compare optimized and unoptimized outputs.

## 4. Versioning

Compiler version lives in `li.release.toml` / `VERSION`; language milestones M1–M4 are tracked separately. Native output layout versioning is documented in docs 06/07/12.
