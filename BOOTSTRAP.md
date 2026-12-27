> English | [中文](BOOTSTRAP.zh.md)

# BOOTSTRAP · Build and Recovery Manual

How to build li from scratch and recover on a clean machine from source + stage0 seed + fire package.

## 1. Toolchain and Host

- Host: Linux x86-64 (tested); Rust 1.101.0 / Cargo 1.101.0 (see `toolchain.lock`), std only, no third-party Rust dependencies
- Helper scripts: Python 3.12 (standard library only)
- Implemented targets: `x86_64-unknown-linux-gnu` (ELF64, static, no libc) and `aarch64-apple-darwin` (Mach-O, verified by in-house emulator)

## 2. Build Stage0 on a Clean Machine

```bash
git clone https://github.com/LiStudioorg/li.git && cd li
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml
LI=compiler/bootstrap/target/release/li
$LI version
$LI run examples/hello.li
```

Workspace target directory is pinned to `compiler/bootstrap/target` by `.cargo/config.toml`, so the binary path is always `compiler/bootstrap/target/release/li`.

## 3. Quality Gates

```bash
bash scripts/run_all_tests.sh          # full gate (build/tests/differential/negative/native)
$LI test                               # 27 files / 68 test functions (with TCP server port)
python3 scripts/selfhost_check.py      # native stage1 lexer differential check
```

## 4. Bootstrap Chain

- **stage0**: Rust seed compiler `li` (`compiler/bootstrap`).
- **stage1 (native ELF)**: compiled directly by the seed from `compiler/li-front/src/main.li`:

```bash
bash scripts/bootstrap_chain.sh
# equivalent to:
$LI build compiler/li-front/src/main.li -O0 --target x86_64-unknown-linux-gnu   -o build/selfhost/stage1_x86_64
```

- Archived binary: `bootstrap/stage1/li-front.stage1.x86_64` with `SHA256SUMS`.
- **stage2 / stage3**: pending. `compiler/li-front` currently emits LASM only, not x86-64 ELF, so native stage1 cannot compile itself yet. `scripts/selfhost_check.py` truthfully checks stage1 lexer output against the seed and prints the pending stage2 note.

## 5. Fire Package

```text
fire-YYYYMMDD/
  SRC.tar.gz        # current source snapshot (no target/build caches)
  STAGE0.tar.gz     # stage0 seed source + leaf crates
  stage0-bin/       # optional multi-platform stage0 binaries
  bootstrap/stage1/ # native x86-64 stage1 ELF + SHA256SUMS
  TESTS.tar.gz      # tests and differential corpus
  BOOTSTRAP.md      # this manual
  build.sh / toolchain.lock / VERSION / licenses
  SHA256SUMS        # verify with sha256sum -c SHA256SUMS
  git.bundle        # full repository (git clone git.bundle)
```

## 6. Restore from Fire Package (Clean Machine)

```bash
tar xzf fire-YYYYMMDD.tar.gz && cd fire-YYYYMMDD
sha256sum -c SHA256SUMS
git clone git.bundle li && cd li
tar xzf ../SRC.tar.gz
tar xzf ../TESTS.tar.gz
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml
./compiler/bootstrap/target/release/li run examples/hello.li
bash scripts/run_all_tests.sh
```

Without Git, extract `SRC.tar.gz` and `STAGE0.tar.gz` into an empty directory and use `build.sh`.

## 7. Compatibility Matrix and Retention

| Compiler | Sources | Notes |
|---|---|---|
| `0.2.1-M2-seed` (stage0) | current li subset | Rust seed; **permanently retained** |
| native stage1 x86-64 | `compiler/li-front` lexer/parser | rebuilt by `scripts/bootstrap_chain.sh`; hash archived |

Principle: source and stage0 are the seeds. Keep every older release that can still build current source; update fire package, SHA256SUMS, signatures, and git.bundle on each release.

## 8. Signed Releases and Automation

- Commits: author `li63050a <li63050@foxmail.com>`, GPG/SSH signed.
- Releases: `sha256sum` manifest plus detached signature over SHA256SUMS; never commit private keys or tokens.
- Version/toolchain pins live in `li.release.toml` and `VERSION`; `scripts/preflight.sh` checks them and CI sets `STRICT_TOOLCHAIN=1`.
- One-click: `./install.sh --script <build|hello|test|preflight|selfhost|bootstrap|fire|backup|release-dryrun>` or `bash scripts/oneclick.sh <cmd>`.
- Bootstrap chain: `bash scripts/bootstrap_chain.sh` builds and archives native x86-64 stage1 and verifies a lexer smoke sample.
- Backup: `bash scripts/backup.sh --out dist` creates `fire-YYYYMMDD.tar.gz` with source, stage0, tests, native stage1, git.bundle, and SHA256SUMS.
- Release: `.github/workflows/release.yml` builds stage0, runs gates, creates fire/source packages and GitHub Release; `.github/workflows/backup.yml` uploads weekly fire-package artifacts (90-day retention).
- User install/upgrade: `install.sh` installs latest release under `~/.local/li/versions/<tag>` and updates `~/.local/li/current` and `~/.local/bin/li`.
