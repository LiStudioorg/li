> English | [中文](06-原生后端AArch64与Mach-O.zh.md)

# 06 · Native Backend: AArch64 Assembler, Mach-O Objects, and Emulator

## 1. Target and Scope

- Target: `aarch64-apple-darwin` (Apple Silicon macOS, LP64, Mach-O, AArch64).
- Implemented executable subset: `i64/bool/str` constants and operations, comparisons/logic, bitwise ops, branches/loops/recursion, function calls (up to 8 args), `__print/__println/__panic/__sys_exit/__print_i64/__println_i64`.
- Outside the subset (`f64`, arrays, structs, string methods, `__env`, etc.) compilation emits a clear diagnostic and never generates wrong code silently.

## 2. Two-Stage Implementation

| Module | Responsibility |
|---|---|
| `aarch64.rs` | LIR → AArch64 machine-code encoder (`Asm` buffer + human-readable `.s`), emits `__li_entry` stub and runtime helper `__li_rt_print_i64`; produces MH_OBJECT bytes |
| `macho_link.rs` | Parses MH_OBJECT, resolves symbols, applies relocations, merges `__text`/`__const`, emits MH_EXECUTE and validates it |
| `arm64_emu.rs` | AArch64 user-mode interpreter loading MH_EXECUTE and returning `{exit_code, stdout, stderr, steps}` |

The build host is Linux x86-64 without macOS/QEMU, so native artifacts are semantically cross-checked by the in-house `arm64_emu` (`li emu <exe>`). It only implements the subset of instructions and syscalls emitted here (`svc #0x80`: `x16=1 exit`, `x16=4 write`), not a general emulator.

## 3. Calling Convention and Frame Layout

- Integer/pointer args in `x0..x7`; return in `x0`; standard prologue/epilogue saves `x29/x30` with `stp`/`ldp`; `sp` stays 16-byte aligned.
- Locals live in stack slots (`ldr/str [sp, #off]`); no register allocator yet.
- String literals use `(ptr,len)` descriptors in `__const`: byte label `Lstrb_i` and descriptor label `Lstrd_i` (`u64 len + u64 ptr`), addressed with `adrp+add :lo12:` (`PAGE21`/`PAGEOFF12` relocations), printed via `write(1, ptr, len)`.
- Booleans are 0/1; comparisons use `cmp` + `cset`; `&&/||` short-circuit; `SHR` uses `asrv`. Division uses `sdiv`, remainder `sdiv + msub`.

## 4. Runtime Helper `__li_rt_print_i64`

Input `x0` = signed i64. Uses a 32-byte stack buffer and `udiv/msub` digit extraction (including `i64::MIN` handled as unsigned magnitude), writes `'-'` for negatives, then `write(1, buf, len)`.

## 5. Entry Stub `__li_entry`

Sets up `sp` (emulator initializes it near top of stack; real macOS kernel sets it), calls `bl main::main`; if `main` returns `i64`, uses it as exit code (`x16=1` + `svc`), otherwise exits 0.

## 6. Mach-O Object (MH_OBJECT)

- Header: `magic=0xFEEDFACF`, `cputype=ARM64`, `filetype=MH_OBJECT`, load commands `LC_SEGMENT_64`, `LC_SYMTAB`, `LC_DYSYMTAB`.
- Sections: `__text` (pure executable code), `__const` (string literals); section headers are 80 bytes.
- Symbols: `nlist_64`; local labels `n_type=0x0E`, global functions `n_type=0x0F`; string table starts with `\0`.
- Relocations: `ARM64_RELOC_UNSIGNED(0)`, `ARM64_RELOC_BRANCH26(2)`, `ARM64_RELOC_PAGE21(3)`, `ARM64_RELOC_PAGEOFF12(4)`.

## 7. Linker (`macho_link.rs`) and MH_EXECUTE

1. Parse object header, segments/sections, symbol table, relocation tables.
2. Merge `__text` and `__const` with alignment; resolve global symbols (duplicate/undefined symbols error); recompute relocation offsets.
3. Apply relocations: `BRANCH26` (±128MB, 4-byte aligned), `PAGE21`, `PAGEOFF12` (alignment checked by access width), `UNSIGNED` (8-byte absolute).
4. Emit MH_EXECUTE: base `vmaddr=0x1_0000_0000`, 16KiB page alignment, single `__TEXT` segment with `__text` (RX) and `__const` (R), `initprot=5`; `LC_UNIXTHREAD` (`ARM_THREAD_STATE64`, `pc=__li_entry`, `sp=0`), `LC_BUILD_VERSION` (macOS 11.0). Before writing, `validate_macho_executable` checks header, ranges, alignment, entry PC inside `__text`, and load commands.

## 8. Emulator (`arm64_emu.rs`)

- Memory: `__TEXT` read-only; 64KiB stack near `0x7FFF0000` growing down; global data mapped by Mach-O `vmaddr/fileoff`.
- Supported instructions: `MOVZ/MOVK`, `ADD/SUB` immediate/register (including `SUBS` flags), `AND/ORR/EOR`, `MUL/MADD/MSUB`, `SDIV/UDIV`, shifts, `LDR/STR(uoff)`, `STRB`, `STP/LDP`, `ADRP/ADD :lo12:`, `CSET`, branches/calls/returns, `SVC #0x80` (exit/write).
- `--max-steps` prevents infinite loops; division-by-zero/invalid instruction/bad access report PC-bearing diagnostics.

## 9. Cross-Validation

`hello`, `fib`, `native_sum`, `native_enum`, and `native_panic` are built for `aarch64-apple-darwin`, checked by `tools/macho_inspect.py`, executed in `li emu`, and compared byte-for-byte with `li run` native x86-64 output (panic exits 101 with stderr `panic: ...`).
