#!/usr/bin/env bash
# 本地测试脚本：构建后运行语言、运行时与缓存端到端测试
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BUILD_DIR="${1:-$ROOT_DIR/build}"

cmake -S "$ROOT_DIR" -B "$BUILD_DIR" -G "${LI_CMAKE_GENERATOR:-Unix Makefiles}" \
    -DCMAKE_BUILD_TYPE=Release ${LI_CMAKE_ARGS:-}
cmake --build "$BUILD_DIR" --parallel

BIN="$BUILD_DIR/李"
if [ -f "$BIN.exe" ]; then
    BIN="$BIN.exe"
fi

python3 "$ROOT_DIR/tests/运行测试.py" --binary "$BIN"
