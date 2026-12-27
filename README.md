# The li Language

**English** | [简体中文](README.zh.md)

**li** is a statically typed, compiled systems language with a fully self-developed toolchain: no LLVM/MLIR and no third-party compiler libraries. It ships its own lexer/parser, type and ownership checker, LIR optimizer, AArch64 Mach-O and x86-64 ELF64 native backends, assembler/object-file/linker, and a self-hosting frontend written in li itself (`compiler/li-front`). The compiler is fully native: `li build`, `li run`, and `li test` go straight from li source through LIR to native ELF64/Mach-O executables.

- **Primary repository (source of truth):** <https://github.com/LiStudioorg/li>
- **Backup mirrors:** <https://gitea.com/LiStudioorg/li> · <https://codeberg.org/LiStudioorg/li>
- Website: <https://listudioorg.github.io/li/> · Documentation: <https://listudioorg.github.io/li/docs/>
- License: [MIT OR Apache-2.0](LICENSE)
- Docs: [docs/](docs/) · Bootstrapping and recovery: [BOOTSTRAP.md](BOOTSTRAP.md) (中文: [BOOTSTRAP.zh.md](BOOTSTRAP.zh.md))
- Version: `0.3.0-dev` (M3 self-hosting milestone) · Roadmap: [ROADMAP.md](ROADMAP.md)

## Quick start (5 minutes)

Requirements: Rust toolchain (see [toolchain.lock](toolchain.lock)), Python 3 (test scripts only), Linux x86-64. Zero external dependencies.

```bash
git clone https://github.com/LiStudioorg/li.git && cd li
./build.sh

# Or manually:
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --manifest-path compiler/bootstrap/Cargo.toml
LI=compiler/bootstrap/target/release/li

$LI version
$LI run examples/hello.li      # Hello, li language!
$LI run examples/fib.li        # 55 / 832040
$LI test                       # language / standard library tests
bash scripts/run_all_tests.sh  # full quality gate
```

Hello world (`examples/hello.li`):

```li
fn main() {
    __println("你好，li 语言！");
}
```

## One-click install and upgrade (GitHub Releases)

The install script downloads fire packages only from this repository's **GitHub Releases**. It installs the latest version by default, entirely under your home directory (default `~/.local`; no system directories):

```bash
curl -fsSL https://raw.githubusercontent.com/LiStudioorg/li/main/install.sh -o install.sh
bash install.sh                      # latest Release; upgrades an older install automatically
bash install.sh --version v0.3.0-dev # pin a specific version
bash install.sh --force              # force reinstall of the same version
bash install.sh --script test        # run a repository script (inside the source repo)
```

- Install layout: `~/.local/li/versions/<tag>/` (fire package + `src/` source tree + `bin/li`), `~/.local/li/current` points to the active version, and `~/.local/bin/li` is the stable entry point.
- Versions come from Release tags and `VERSION` / `li.release.toml`; CI enforces exact toolchain versions (Rust 1.101.0, Python 3.12) and `Cargo.lock` via `scripts/preflight.sh` to prevent drift.
- On restricted networks, run `bash install.sh --from-source` inside the repository to build and install from source; regular upgrades still use Releases.

## Repository layout

```text
li/
├── Cargo.toml               # Cargo workspace
├── crates/                  # extracted leaf crates: li-ast / li-lexer / li-parser / li-astdump / li-tomlkit
├── compiler/
│   ├── bootstrap/           # Rust seed compiler stage0 (crate li-seed, bin li)
│   └── li-front/            # self-hosting li frontend (lexer / parser / emitter / package mode)
├── runtime/                 # runtime notes and builtin primitive index
├── stdlib/                  # standard/official libraries (written in li; libs -> stdlib compatibility link)
├── targets/                 # target registry (CPU/GPU/NPU/...)
├── tests/                   # language tests, end-to-end tests, negative cases
├── examples/                # runnable examples
├── docs/                    # architecture, language spec, backends, acceptance reports
├── scripts/                 # build, diff, bootstrap and quality-gate scripts
├── bootstrap/               # stage0 seed index and recovery notes
├── toolchain.lock           # host toolchain lock
├── build.sh / Makefile
└── .github/                 # CI, Issue/PR templates
```

Workspace crates: `li-seed` (driver/sema/native backends), `li-ast`, `li-lexer`, `li-parser`, `li-astdump`, `li-tomlkit`. Build output still goes to `compiler/bootstrap/target/release/li` (see `.cargo/config.toml`) so script paths stay stable.

## Language and backend capabilities

| Capability | Status |
|---|---|
| Lexer/parser, static types, move semantics and borrow checking, `unsafe(id,reason,invariant)` three-tier audit | ✅ |
| `struct`, arrays, `enum`/`match`, `&mut` local exclusive borrows, `impl` methods and associated functions, `const` | ✅ |
| LIR optimizer v1 (constant folding, algebraic simplification, jump simplification, DCE) | ✅ on by default (`-O1`) |
| Native-only pipeline (`li build`/`run`/`test` → native ELF64/Mach-O) | ✅ |
| AArch64 assembler → Mach-O → in-house linker (`aarch64-apple-darwin`, cross-validated with in-house emulator) | ✅ |
| x86-64 encoder → ELF64 → in-house linker (`x86_64-unknown-linux-gnu`, runs directly on host) | ✅ |
| li self-hosting frontend: lexer/parser/LASM emitter; native x86-64 stage1 ELF passes lexer differential samples | 🚧 M3 in progress (native x86-64 emitter for stage2 pending) |
| Other targets (GPU/NPU/DSP/FPGA/mobile/bare-metal, 78 total) | registered, not implemented (reported honestly) |
| Generics/traits/closures/enums with payloads, etc. | ⏳ see ROADMAP |

## Self-hosting and backups

See [BOOTSTRAP.md](BOOTSTRAP.md) for the bootstrap chain and offline recovery; seed compiler source and build lock live in `compiler/bootstrap/`, `bootstrap/`, and `toolchain.lock`. Every release archives source, the stage0 seed, SHA256SUMS, and a git.bundle fire package.

## Contributing and security

- Contributing guide: [CONTRIBUTING.md](CONTRIBUTING.md)
- Code of conduct: [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- Vulnerability reports: [SECURITY.md](SECURITY.md)
- Changelog: [CHANGELOG.md](CHANGELOG.md) · Roadmap: [ROADMAP.md](ROADMAP.md)
