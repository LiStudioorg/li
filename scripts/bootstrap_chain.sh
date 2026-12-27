#!/usr/bin/env bash
# =====================================================================
# li 原生自举链（Native bootstrap chain）
# 1) 种子编译器（Rust）把自研前端 compiler/li-front 编译为 x86-64 原生 ELF stage1；
# 2) 归档到 bootstrap/stage1/li-front.stage1.x86_64；
# 3) 用 stage1 原生二进制对样例做词法冒烟，并与种子 `li tokens` 逐字节比对。
# 说明：li-front 目前仍只输出 LASM，尚未具备 x86-64 发射器，因此 stage1→stage2 原生自举
# 仍待完成；本脚本不伪造 stage2。
# =====================================================================
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
LI="$ROOT/compiler/bootstrap/target/release/li"
OUT="$ROOT/build/selfhost"
mkdir -p "$OUT"
if [ ! -x "$LI" ]; then
  echo "错误：未找到种子编译器 $LI，请先 cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml" >&2
  exit 1
fi
echo "[1/3] 种子编译 li-front → 原生 x86-64 ELF stage1 ..."
"$LI" build compiler/li-front/src/main.li -O0 --target x86_64-unknown-linux-gnu -o "$OUT/stage1_x86_64" | tail -1
echo "[2/3] 归档 bootstrap/stage1/li-front.stage1.x86_64 ..."
mkdir -p "$ROOT/bootstrap/stage1"
cp "$OUT/stage1_x86_64" "$ROOT/bootstrap/stage1/li-front.stage1.x86_64"
( cd "$ROOT/bootstrap/stage1" && sha256sum li-front.stage1.x86_64 > SHA256SUMS )
echo "[3/3] 原生 stage1 词法冒烟（examples/hello.li）..."
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
LI_FRONT_INPUT=examples/hello.li "$OUT/stage1_x86_64" > "$tmp/stage1.toks"
"$LI" tokens examples/hello.li > "$tmp/seed.toks"
cmp "$tmp/stage1.toks" "$tmp/seed.toks"
echo "原生自举链完成：stage1_x86_64 = $(stat -c%s "$OUT/stage1_x86_64" 2>/dev/null || stat -f%z "$OUT/stage1_x86_64") 字节（stage2 原生发射器待实现）"
