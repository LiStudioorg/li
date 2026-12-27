#!/usr/bin/env bash
# 一键备份：生成火种包 + git.bundle + SHA256SUMS，可指定输出目录。
# 用法：scripts/backup.sh [--out DIR] [--date YYYYMMDD]
set -euo pipefail
cd "$(dirname "$0")/.."
OUTDIR="$PWD/build"; DAY="$(date +%Y%m%d)"
while [ $# -gt 0 ]; do case "$1" in --out) OUTDIR="$2"; shift 2;; --date) DAY="$2"; shift 2;; *) echo "未知参数 $1"; exit 2;; esac; done
mkdir -p "$OUTDIR"
bash scripts/bootstrap_chain.sh >/dev/null
bash scripts/make_fire_package.sh "$DAY" >/dev/null
cp "build/fire-$DAY.tar.gz" "$OUTDIR/fire-$DAY.tar.gz"
( cd "$OUTDIR" && sha256sum "fire-$DAY.tar.gz" > "fire-$DAY.sha256" )
echo "备份完成：$OUTDIR/fire-$DAY.tar.gz ($(sha256sum "$OUTDIR/fire-$DAY.tar.gz" | cut -d' ' -f1))"
