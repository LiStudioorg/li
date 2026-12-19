#!/usr/bin/env bash
# 本地构建脚本：生成 build/李（或 build/李.exe）
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUILD_DIR="${1:-$ROOT_DIR/build}"
BUILD_TYPE="${2:-Release}"

cmake -S "$ROOT_DIR" -B "$BUILD_DIR" -G "${LI_CMAKE_GENERATOR:-Unix Makefiles}" \
    -DCMAKE_BUILD_TYPE="$BUILD_TYPE" ${LI_CMAKE_ARGS:-}
cmake --build "$BUILD_DIR" --parallel

BIN="$BUILD_DIR/李"
if [ -f "$BIN.exe" ]; then
    BIN="$BIN.exe"
fi
echo "构建完成：$BIN"
