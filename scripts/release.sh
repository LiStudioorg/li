#!/usr/bin/env bash
# 自动构建发行版本：preflight → 构建 stage0 → 测试 → 生成火种包/源码包/SHA256SUMS →（可选）打 tag/创建 GitHub Release。
# 用法：scripts/release.sh [--dry-run] [--tag vX.Y]
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$PWD"; export PATH="$HOME/.cargo/bin:$PATH"
DRY=0; TAG=""
while [ $# -gt 0 ]; do case "$1" in --dry-run) DRY=1; shift;; --tag) TAG="$2"; shift 2;; *) echo "未知参数 $1"; exit 2;; esac; done
VER=$(python3 -c "import tomllib;print(tomllib.load(open('li.release.toml','rb'))['project']['version'])")
TAG="${TAG:-v$VER}"
DIST="$ROOT/build/dist"; mkdir -p "$DIST"
bash scripts/preflight.sh
cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml
"$ROOT/compiler/bootstrap/target/release/li" run examples/hello.li
bash scripts/make_fire_package.sh "$(date +%Y%m%d)"
DAY="$(date +%Y%m%d)"
cp "build/fire-$DAY.tar.gz" "$DIST/fire-$DAY.tar.gz"
cp "build/fire-$DAY.tar.gz" "$DIST/fire-${TAG#v}.tar.gz"
# 源码发行包（排除 target/build/.li-cache/.git）
tar --exclude='./compiler/bootstrap/target' --exclude='./build' --exclude='./.li-cache' --exclude='./.git' --exclude='__pycache__' -czf "$DIST/li-$TAG-src.tar.gz" .
( cd "$DIST" && rm -f SHA256SUMS && sha256sum fire-$DAY.tar.gz fire-${TAG#v}.tar.gz li-$TAG-src.tar.gz > SHA256SUMS )
cat "$DIST/SHA256SUMS"
if [ "$DRY" = "1" ]; then echo "[dry-run] 未打 tag/未创建 Release；产物在 $DIST"; exit 0; fi
if [ -n "${GITHUB_TOKEN:-${GH_TOKEN:-}}" ]; then
  git tag -s "$TAG" -m "li $TAG" || true
  git push origin "$TAG" || true
  gh release view "$TAG" >/dev/null 2>&1 || gh release create "$TAG" "$DIST"/* --title "li $TAG" --notes "li $TAG 自动发行：含火种包、源码包、SHA256SUMS"
  gh release upload "$TAG" "$DIST"/* --clobber
  echo "已发布 GitHub Release $TAG"
else
  echo "未设置 GITHUB_TOKEN，仅产物：$DIST（CI release.yml 会自动发布）"
fi
