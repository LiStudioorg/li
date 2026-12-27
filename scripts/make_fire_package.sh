#!/usr/bin/env bash
# 生成最小「火种包」：源码 + stage0 种子 + 测试 + 构建脚本 + 文档 + 校验和 + git.bundle
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
DAY="${1:-$(date +%Y%m%d)}"
OUT="$ROOT/build/fire-$DAY"
rm -rf "$OUT"; mkdir -p "$OUT/stage0-bin"
SRC_ITEMS=(Cargo.toml Cargo.lock .cargo crates compiler runtime stdlib libs runtime/README.md targets tests examples docs scripts tools audit bootstrap build.sh Makefile install.sh li.release.toml README.md LICENSE LICENSE-MIT LICENSE-APACHE CONTRIBUTING.md CODE_OF_CONDUCT.md SECURITY.md BOOTSTRAP.md CHANGELOG.md ROADMAP.md VERSION toolchain.lock .github .gitignore)
# 去重并过滤不存在的条目
ITEMS=()
for x in "${SRC_ITEMS[@]}"; do [ -e "$ROOT/$x" ] && ITEMS+=("$x"); done
tar --exclude='compiler/bootstrap/target' --exclude='__pycache__' --exclude='*.pyc' -czf "$OUT/SRC.tar.gz" "${ITEMS[@]}"
tar --exclude='compiler/bootstrap/target' --exclude='__pycache__' -czf "$OUT/STAGE0.tar.gz" compiler/bootstrap crates Cargo.toml Cargo.lock .cargo toolchain.lock
tar --exclude='__pycache__' --exclude='*.pyc' -czf "$OUT/TESTS.tar.gz" tests scripts/diff_*.py scripts/selfhost_check.py scripts/run_negative_tests.py compiler/li-front/corpus compiler/li-front/emit_corpus
cp build.sh toolchain.lock BOOTSTRAP.md VERSION LICENSE LICENSE-MIT LICENSE-APACHE "$OUT/"
LI="$ROOT/compiler/bootstrap/target/release/li"
if [ -x "$LI" ]; then cp "$LI" "$OUT/stage0-bin/li-x86_64-unknown-linux-gnu"; fi
# 带上最新自举链产物（stage1/stage2 编译器镜像与 LASM），便于离线重建与后续 li 编译 li
for st in 1 2; do
  D="$OUT/bootstrap/stage$st"; mkdir -p "$D"
  for ext in lasm libc; do
    S="$ROOT/build/selfhost/stage${st}_pkg.$ext"
    [ -s "$S" ] && cp "$S" "$D/li-front.stage$st.$ext"
  done
  ( cd "$D" && sha256sum * > SHA256SUMS 2>/dev/null || true )
done
if [ -d .git ]; then git bundle create "$OUT/git.bundle" --all >/dev/null 2>&1 || true; fi
( cd "$OUT" && sha256sum SRC.tar.gz STAGE0.tar.gz TESTS.tar.gz build.sh toolchain.lock BOOTSTRAP.md VERSION LICENSE LICENSE-MIT LICENSE-APACHE stage0-bin/* bootstrap/stage1/* bootstrap/stage2/* git.bundle 2>/dev/null > SHA256SUMS )
tar -czf "$ROOT/build/fire-$DAY.tar.gz" -C "$ROOT/build" "fire-$DAY"
echo "火种包：$ROOT/build/fire-$DAY.tar.gz"
ls -l "$ROOT/build/fire-$DAY.tar.gz"
