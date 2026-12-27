#!/usr/bin/env bash
# 自举构建链（固定流程）：
#   1) Rust 编译 Rust 版种子编译器 stage0
#   2) stage0 编译 li 自举前端 → stage1 自举编译器镜像
#   3) stage1 编译自身源码 → stage2（以后默认使用这一份）
#   4) 可选：stage2 再编译自身 → stage3 并比较哈希（--verify）
# 用法：scripts/bootstrap_chain.sh [--verify] [--skip-stage2]
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"
export PATH="$HOME/.cargo/bin:$PATH"
LI="$ROOT/compiler/bootstrap/target/release/li"
OUT="$ROOT/build/selfhost"
mkdir -p "$OUT"
VERIFY=0; SKIP2=0
for a in "$@"; do case "$a" in --verify) VERIFY=1;; --skip-stage2) SKIP2=1;; esac; done

bash scripts/preflight.sh
echo "[1/4] Rust 编译 stage0 种子编译器..."
cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml

echo "[2/4] stage0 用 Rust 种子的 li build 编译 li 前端 → stage1..."
"$LI" build compiler/li-front/src/main.li -O0 --target bytecode -o "$OUT/stage1_seed.libc"

if [ "$SKIP2" = "1" ]; then echo "已跳过 stage2/stage3（--skip-stage2）"; exit 0; fi
echo "[3/4] stage1 编译 li 前端自身源码 → stage2（耗时较长，约 10+ 分钟）..."
timeout 3600 env LI_FRONT_PKG=compiler/li-front LI_ROOT="$ROOT" LI_FRONT_CMD=lasm \
  "$LI" vm "$OUT/stage1_seed.libc" --max-steps 100000000000 > "$OUT/stage2.lasm"
"$LI" asm "$OUT/stage2.lasm" -o "$OUT/stage2.libc"

if [ "$VERIFY" = "1" ]; then
  echo "[4/4] stage2 再编译自身 → stage3 并比较哈希..."
  timeout 3600 env LI_FRONT_PKG=compiler/li-front LI_ROOT="$ROOT" LI_FRONT_CMD=lasm \
    "$LI" vm "$OUT/stage2.libc" --max-steps 100000000000 > "$OUT/stage3.lasm"
  "$LI" asm "$OUT/stage3.lasm" -o "$OUT/stage3.libc"
  cmp "$OUT/stage2.lasm" "$OUT/stage3.lasm"
  cmp "$OUT/stage2.libc" "$OUT/stage3.libc"
  echo "自举验证通过：stage2 == stage3"
fi
echo "当前默认自举编译器：$OUT/stage2.libc"
