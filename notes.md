> English | [中文](notes.zh.md)

# notes.md · Engineering Notes (Current Baseline)

## 1. Current State

- The compiler is pure native: source is compiled straight to native ELF64/Mach-O executables.
- Two implemented backends: x86-64 Linux ELF64 (full language features used by the project) and AArch64 Apple macOS Mach-O (i64/bool/str subset).
- `li run` and `li test` compile to native x86-64 ELF and execute in separate child processes; panic writes stderr and exits 101 on both backends.
- `compiler/li-front` is written in li; its native stage1 ELF is archived and passes lexer differentials, but it only emits LASM, so native stage2/stage3 self-hosting is pending.

## 2. Key Fixes Recorded During Development

- **x86-64 >6 args**: removed compile-time rejection; prologue reads args 7+ from `[rbp+16+(i-6)*8]`; call site pushes extra args right-to-left, reserves 8 bytes when count is odd to preserve 16-byte alignment, restores `rsp` after call; capabilities max_args raised to 64.
- **Native runtime for `li run`/`li test`**: runtime state passed via `R14` (envp) and `R15` (bump heap); syscalls for write/exit/read/write file/time/socket; string descriptors `{len,ptr}`; string ops handle UTF-8 codepoint length/slice/ord/from_i64/from_f64; arrays grow by reallocating bump heap; structs use stack/heap field slots.
- **AArch64 validation without macOS hardware**: self-built `arm64_emu` executes emitted instruction subset (`svc #0x80` exit/write) with `--max-steps`; independent `tools/macho_inspect.py` validates MH_OBJECT/MH_EXECUTE; ELF equivalent `tools/elf_inspect.py` validates ET_REL/ET_EXEC.
- **Optimizer v1**: constant folding/propagation, algebraic simplification, jump simplification, unreachable-block removal, liveness DCE (does not delete trapping div/rem), vreg slot compaction; `-O1` default, `-O0` disables; `-O1` and `-O0` outputs must match.
- **Language semantics fixes**:
  - arithmetic right shift fixed (was logical on one path) — exposed by arithmetic test.
  - `match` exhaustiveness rules: enums cover all variants or wildcard; bool both literals; i64/str need wildcard; duplicates/unknown variants diagnosed.
  - branch-sensitive moves: each branch starts from same moved snapshot; terminating branches excluded from merge; non-terminating branches union; loops union pre/post.
  - `&mut T` local borrow records mutable loan and resolves `*r` to source local; conflicting access rejected; `&mut` params are read-only views (write-back unsupported).
  - parser permits empty `;` statements and omits semicolons after block-like statements.
- **String slicing performance**: li runtime `__str_ord` added for O(1) codepoint access; string boundary cache and `Rc`-shared clone reduce front-end parse cost.

## 3. Writing li Code: Practical Rules

- `str` values are moved by `==`/`!=`/`+`; clone when reuse is needed.
- `assert_eq_str` and `assert_*` message args take `str` by value.
- Combine branch results with `let x: T = if cond { a } else { b };` where possible.
- `&expr` only borrows locals/fields/array elements, not literals; bind literals to a local first.
- Array `push/pop/set` require a direct local `let mut` variable; struct field arrays need clone → modify → write back.
- Empty array pattern: `let mut a: [i64] = [0]; a.pop();`.
- `for-in` over an array moves it; clone first if reused.
- Library tests get an implicit package alias (e.g. `base`); do not `use core::base;` inside its own tests. Standalone tests/examples need explicit `use core::base;`.
- Test functions must not print unrelated stdout lines; `li test` counts `[测试] … 通过`.
- AArch64 subset remains i64/bool/str; x86-64 supports f64/arrays/structs/string methods/`__env` and >6 args.

## 4. Design Decisions

| Decision | Choice | Rationale |
|---|---|---|
| Execution model | Compile to static native ELF/Mach-O, run in child process | No interpreter; exit codes/signals match deployment |
| AArch64 verification | `arm64_emu` + `macho_inspect.py` + Rust validation | Build host is Linux x86-64 with no Apple Silicon |
| Mach-O layout | Single `__TEXT` RX segment, base `0x1_0000_0000`, 16KB pages, `LC_UNIXTHREAD`, `LC_BUILD_VERSION` | Minimal macOS ARM64 executable layout; real hardware validation pending |
| Target registry | `scripts/gen_targets.py` generates 80 TOMLs; driver validates | Auditable registry; 2 implemented, 78 unimplemented |
| Test counting | stdout `[测试] … 通过` lines + exit code | Simple cross-process protocol; structured channel pending |
| Artifact layout | `-o X` writes executable `X` plus `X.o` and optional `.s` | Independent inspection of object and executable |
| Comments/docs | Bilingual: English default + `.zh.md`; comments Chinese + ` | EN:` | Project requirement; translated manually without online APIs |

## 5. Pitfalls

- `tomlmini` supports only project TOML subset.
- `targets.toml` is declarative metadata, not enforced by driver yet.
- TCP tests need real `LI_TEST_TCP_PORT`; port 0 makes loopback test fail rather than skip.
- `build/` and `compiler/bootstrap/target/` are ignored; clean rebuild removes cache.
- Do not commit secrets; push needs valid GitHub credentials.

## 6. Current Measured Snapshot

- `cargo test --release --locked`: 15 integration + 5 unit tests pass.
- `li test`: 27 files / 68 functions with TCP echo server.
- `run_negative_tests.py`: 37/37; `diff_backends.py`: 5/5; `bench.py`: 4/4; `diff_front.py` hello 1/1; `selfhost_check.py`: 4/4 tokens.
- Targets: 80 registered, 2 implemented, 78 unimplemented.
- Official libraries: 14, 35 library test functions, 8 unsafe blocks (fs 2, process 2, tcp 4).
