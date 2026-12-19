#!/usr/bin/env bash
# 从当前源码构建并安装到 ~/.li（可执行文件在 ~/.li/bin，缓存在 ~/.li/缓存）
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
PREFIX="${LI_PREFIX:-$HOME/.li}"

bash "$ROOT_DIR/scripts/构建.sh" "$ROOT_DIR/build" Release
BIN="$ROOT_DIR/build/李"
if [ -f "$BIN.exe" ]; then
    BIN="$BIN.exe"
fi

mkdir -p "$PREFIX/bin" "$PREFIX/缓存"
cp -f "$BIN" "$PREFIX/bin/李"
chmod +x "$PREFIX/bin/李"

cat > "$PREFIX/env.sh" <<EOF
# 由 scripts/本地安装.sh 生成
export PATH="$PREFIX/bin:\$PATH"
export LI_CACHE_DIR="$PREFIX/缓存"
EOF

echo "已安装：$PREFIX/bin/李"
echo "默认缓存目录：$PREFIX/缓存"
echo "请执行：source \"$PREFIX/env.sh\" 以将 李 加入 PATH"
