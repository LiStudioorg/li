#!/usr/bin/env bash
# 生成最小「火种包」：源码 + stage0 种子 + 原生 stage1 + 测试 + 构建脚本 + 文档 + 校验和 + git.bundle
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
DAY="${1:-$(date +%Y%m%d)}"
OUT="$ROOT/build/fire-$DAY"
rm -rf "$OUT"; mkdir -p "$OUT/stage0-bin" "$OUT/bootstrap/stage1"
SRC_ITEMS=(Cargo.toml Cargo.lock .cargo crates compiler runtime stdlib libs runtime/README.md targets tests examples docs scripts tools audit bootstrap build.sh Makefile install.sh li.release.toml README.md README.zh.md BOOTSTRAP.md BOOTSTRAP.zh.md todo.md todo.zh.md HANDOFF.md HANDOFF.zh.md CHANGELOG.md CHANGELOG.zh.md ROADMAP.md ROADMAP.zh.md notes.md notes.zh.md LICENSE LICENSE-MIT LICENSE-APACHE CONTRIBUTING.md CODE_OF_CONDUCT.md SECURITY.md BOOTSTRAP.md CHANGELOG.md ROADMAP.md VERSION toolchain.lock .github .gitignore)
ITEMS=()
for x in "${SRC_ITEMS[@]}"; do [ -e "$ROOT/$x" ] && ITEMS+=("$x"); done
tar --exclude='compiler/bootstrap/target' --exclude='__pycache__' --exclude='*.pyc' -czf "$OUT/SRC.tar.gz" "${ITEMS[@]}"
tar --exclude='compiler/bootstrap/target' --exclude='__pycache__' -czf "$OUT/STAGE0.tar.gz" compiler/bootstrap crates Cargo.toml Cargo.lock .cargo toolchain.lock
tar --exclude='__pycache__' --exclude='*.pyc' -czf "$OUT/TESTS.tar.gz" tests scripts/diff_*.py scripts/selfhost_check.py scripts/run_negative_tests.py compiler/li-front/corpus
cp build.sh toolchain.lock BOOTSTRAP.md VERSION LICENSE LICENSE-MIT LICENSE-APACHE "$OUT/"
LI="$ROOT/compiler/bootstrap/target/release/li"
if [ -x "$LI" ]; then cp "$LI" "$OUT/stage0-bin/li-x86_64-unknown-linux-gnu"; fi
# 带上原生 stage1 ELF（若尚未生成则尝试复用归档版本）
for cand in "$ROOT/build/selfhost/stage1_x86_64" "$ROOT/bootstrap/stage1/li-front.stage1.x86_64"; do
  if [ -s "$cand" ]; then
    cp "$cand" "$OUT/bootstrap/stage1/li-front.stage1.x86_64"
    ( cd "$OUT/bootstrap/stage1" && sha256sum li-front.stage1.x86_64 > SHA256SUMS )
    break
  fi
done
rmdir "$OUT/bootstrap/stage1" 2>/dev/null || true
if [ -d .git ]; then git bundle create "$OUT/git.bundle" --all >/dev/null 2>&1 || true; fi
(
  cd "$OUT"
  : > SHA256SUMS
  for f in SRC.tar.gz STAGE0.tar.gz TESTS.tar.gz build.sh toolchain.lock BOOTSTRAP.md VERSION LICENSE LICENSE-MIT LICENSE-APACHE stage0-bin/* bootstrap/stage1/* git.bundle; do
    [ -f "$f" ] && sha256sum "$f" >> SHA256SUMS
  done
  sort -k2 -o SHA256SUMS SHA256SUMS
)
tar -czf "$ROOT/build/fire-$DAY.tar.gz" -C "$ROOT/build" "fire-$DAY"
echo "火种包：$ROOT/build/fire-$DAY.tar.gz"
ls -l "$ROOT/build/fire-$DAY.tar.gz"
