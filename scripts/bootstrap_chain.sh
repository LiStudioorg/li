#!/usr/bin/env bash
# 自举构建链（固定流程，可断点复用 build/selfhost 下非空产物）：
#   1) Rust 编译 Rust 版种子编译器 stage0
#   2) 种子/归档 stage1 → stage0 编译 li 自举前端得到 stage1 自举编译器（stage1_pkg）
#   3) stage1 编译自身源码 → stage2_pkg（以后默认使用这一份）
#   4) 可选 --verify：stage2 再编译自身 → stage3_pkg，要求 LASM 与镜像哈希一致
# 用法：scripts/bootstrap_chain.sh [--verify] [--skip-stage2]
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
export PATH="$HOME/.cargo/bin:$PATH"
LI="$ROOT/compiler/bootstrap/target/release/li"
OUT="$ROOT/build/selfhost"; mkdir -p "$OUT"
VERIFY=0; SKIP2=0
for a in "$@"; do case "$a" in --verify) VERIFY=1;; --skip-stage2) SKIP2=1;; *) echo "未知参数：$a"; exit 2;; esac; done

bash scripts/preflight.sh
echo "[1/4] Rust 编译 stage0 种子编译器..."
cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml

echo "[2/4] stage0 构建 li 前端自举编译器 stage1..."
# 归档 stage1：.lasm 由 Git 跟踪；.libc 二进制不入库，缺失时现场用 li asm 生成。
if [ ! -s "$OUT/stage1_pkg.lasm" ] && [ -s "$ROOT/bootstrap/stage1/li-front.stage1.lasm" ]; then
  cp "$ROOT/bootstrap/stage1/li-front.stage1.lasm" "$OUT/stage1_pkg.lasm"
  if [ -s "$ROOT/bootstrap/stage1/li-front.stage1.libc" ]; then
    cp "$ROOT/bootstrap/stage1/li-front.stage1.libc" "$OUT/stage1_pkg.libc"
  else
    rm -f "$OUT/stage1_pkg.libc"
  fi
  echo "  复用归档 bootstrap/stage1/li-front.stage1.lasm → build/selfhost/stage1_pkg.lasm"
fi
if [ ! -s "$OUT/stage1_pkg.lasm" ]; then
  echo "  用种子运行 li 前端包模式发射 stage1 LASM（预计数分钟）..."
  LI_ROOT="$ROOT" LI_FRONT_PKG=compiler/li-front LI_FRONT_CMD=lasm LI_MAX_STEPS=100000000000 \
    "$LI" run compiler/li-front/src/main.li --policy allow > "$OUT/stage1_pkg.lasm"
fi
[ -s "$OUT/stage1_pkg.libc" ] || "$LI" asm "$OUT/stage1_pkg.lasm" -o "$OUT/stage1_pkg.libc"

if [ "$SKIP2" = "1" ]; then echo "已跳过 stage2/stage3（--skip-stage2）"; exit 0; fi
if [ ! -s "$OUT/stage2_pkg.lasm" ]; then
  echo "[3/4] stage1 编译 li 前端自身源码 → stage2（耗时较长，约 10+ 分钟）..."
  timeout 3600 env LI_FRONT_PKG=compiler/li-front LI_ROOT="$ROOT" LI_FRONT_CMD=lasm \
    "$LI" vm "$OUT/stage1_pkg.libc" --max-steps 100000000000 > "$OUT/stage2_pkg.lasm"
else echo "[3/4] 复用已有 stage2_pkg.lasm"; fi
[ -s "$OUT/stage2_pkg.libc" ] || "$LI" asm "$OUT/stage2_pkg.lasm" -o "$OUT/stage2_pkg.libc"

if [ "$VERIFY" = "1" ]; then
  echo "[4/4] stage2 再编译自身 → stage3 并比较哈希..."
  if [ ! -s "$OUT/stage3_pkg.lasm" ]; then
    timeout 3600 env LI_FRONT_PKG=compiler/li-front LI_ROOT="$ROOT" LI_FRONT_CMD=lasm \
      "$LI" vm "$OUT/stage2_pkg.libc" --max-steps 100000000000 > "$OUT/stage3_pkg.lasm"
  else echo "  复用已有 stage3_pkg.lasm"; fi
  [ -s "$OUT/stage3_pkg.libc" ] || "$LI" asm "$OUT/stage3_pkg.lasm" -o "$OUT/stage3_pkg.libc"
  cmp "$OUT/stage2_pkg.lasm" "$OUT/stage3_pkg.lasm"
  cmp "$OUT/stage2_pkg.libc" "$OUT/stage3_pkg.libc"
  echo "自举验证通过：stage2 == stage3"
fi
echo "当前默认自举编译器：$OUT/stage2_pkg.libc"
