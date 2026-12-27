#!/usr/bin/env bash
# li 一键安装 / 升级 / 一键执行脚本
# 默认从 GitHub Releases 获取最新火种包，安装到用户目录 ~/.local（不污染系统目录）。
# 用法：
#   ./install.sh                          # 获取最新发行版；已有旧版则自动升级
#   ./install.sh --version v0.3.0-dev     # 手动指定版本（也可写 0.3.0-dev）
#   ./install.sh --force                  # 同版本也强制重装
#   ./install.sh --prefix ~/.local        # 安装基目录（bin 与 li/versions 都在其下）
#   ./install.sh --script test            # 一键执行指定脚本（build/hello/test/selfhost/bootstrap/fire/backup/release-dryrun）
#   ./install.sh --from-source            # 仅开发者：从当前源码树构建安装
# 环境变量：LI_REPO、LI_API_BASE、LI_DOWNLOAD_BASE（可替换镜像/测试）
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO="${LI_REPO:-LiStudioorg/li}"
API_BASE="${LI_API_BASE:-https://api.github.com}"
DL_BASE="${LI_DOWNLOAD_BASE:-https://github.com}"
PREFIX="${HOME}/.local"
VERSION="latest"; RUN_SCRIPT=""; FROM_SOURCE=0; FORCE=0
usage(){ sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'; }
while [ $# -gt 0 ]; do
  case "$1" in
    --version) [ $# -ge 2 ] || { echo "--version 需要参数"; exit 2; }; VERSION="$2"; shift 2;;
    --prefix) [ $# -ge 2 ] || { echo "--prefix 需要参数"; exit 2; }; PREFIX="$2"; shift 2;;
    --script) [ $# -ge 2 ] || { echo "--script 需要参数"; exit 2; }; RUN_SCRIPT="$2"; shift 2;;
    --from-source) FROM_SOURCE=1; shift;;
    --force) FORCE=1; shift;;
    -h|--help) usage; exit 0;;
    *) echo "未知参数：$1（用 --help 查看用法）"; exit 2;;
  esac
done
BINDIR="${LI_BIN_DIR:-$PREFIX/bin}"
INSTALL_ROOT="${LI_INSTALL_ROOT:-$PREFIX/li}"
if [ -n "$RUN_SCRIPT" ]; then
  if [ ! -f "$SCRIPT_DIR/scripts/oneclick.sh" ]; then echo "当前目录不含仓库脚本，请在 li 源码仓库内使用 --script"; exit 2; fi
  exec bash "$SCRIPT_DIR/scripts/oneclick.sh" "$RUN_SCRIPT"
fi
export PATH="$HOME/.cargo/bin:$PATH"

# 解析目标版本
if [ "$FROM_SOURCE" = "1" ]; then
  CFG_VER=$(python3 -c "import tomllib;print(tomllib.load(open('$SCRIPT_DIR/li.release.toml','rb'))['project']['version'])" 2>/dev/null || cat "$SCRIPT_DIR/VERSION")
  [ "$VERSION" = "latest" ] && VERSION="$CFG_VER"
fi
if [ "$VERSION" = "latest" ]; then
  echo "查询最新发行版：$API_BASE/repos/$REPO/releases/latest"
  TAG=$(curl -fsSL -H "Accept: application/vnd.github+json" "$API_BASE/repos/$REPO/releases/latest" | python3 -c 'import json,sys; print(json.load(sys.stdin)["tag_name"])') || { echo "无法获取最新发行版（检查网络或仓库是否已有 Release；也可用 --version 指定版本）"; exit 1; }
  VERSION="$TAG"
fi
[[ "$VERSION" == v* ]] && TAG="$VERSION" || TAG="v$VERSION"
VER="${TAG#v}"
VER_DIR="$INSTALL_ROOT/versions/$TAG"

# 检测已有安装版本
CUR_TAG=""
if [ -L "$INSTALL_ROOT/current" ] || [ -d "$INSTALL_ROOT/current" ]; then
  CUR_TAG="$(basename "$(readlink -f "$INSTALL_ROOT/current" 2>/dev/null || true)")"
elif [ -f "$INSTALL_ROOT/current/VERSION" ]; then CUR_TAG="v$(cat "$INSTALL_ROOT/current/VERSION")"; fi
if [ -n "$CUR_TAG" ] && [ "$CUR_TAG" = "$TAG" ] && [ "$FORCE" = "0" ] && [ "$FROM_SOURCE" = "0" ]; then
  echo "已是最新版本 $TAG（目录 $VER_DIR）；如需重装请加 --force"
  mkdir -p "$BINDIR"; ln -sfn "$INSTALL_ROOT/current/bin/li" "$BINDIR/li"
  exit 0
fi

if [ "$FROM_SOURCE" = "1" ]; then
  echo "从源码构建 li $VER → $VER_DIR"
  STRICT_TOOLCHAIN=0 bash "$SCRIPT_DIR/scripts/preflight.sh"
  cargo build --release --locked --manifest-path "$SCRIPT_DIR/compiler/bootstrap/Cargo.toml"
  mkdir -p "$VER_DIR/bin"; cp "$SCRIPT_DIR/compiler/bootstrap/target/release/li" "$VER_DIR/bin/li"; chmod +x "$VER_DIR/bin/li"
  printf '%s\n' "$VER" > "$VER_DIR/VERSION"
else
  FIRE_URL="$DL_BASE/$REPO/releases/download/$TAG/fire-$VER.tar.gz"
  TMP="$(mktemp -d)"; trap 'rm -rf "$TMP"' EXIT
  echo "下载发行火种包：$FIRE_URL"
  curl -fsSL "$FIRE_URL" -o "$TMP/fire.tar.gz" || { echo "未找到发行资产 fire-$VER.tar.gz（该版本可能尚未发布）"; exit 1; }
  if curl -fsSL "$DL_BASE/$REPO/releases/download/$TAG/SHA256SUMS" -o "$TMP/SHA256SUMS" 2>/dev/null; then
    EXPECT="$(awk -v f="fire-$VER.tar.gz" '$2==f {print $1}' "$TMP/SHA256SUMS" | head -1)"
    if [ -n "$EXPECT" ]; then
      ACTUAL="$(sha256sum "$TMP/fire.tar.gz" | awk '{print $1}')"
      [ "$ACTUAL" = "$EXPECT" ] || { echo "SHA256 校验失败：期望 $EXPECT，实际 $ACTUAL"; exit 1; }
      echo "SHA256 校验通过"
    fi
  else echo "[提示] 未取到 SHA256SUMS，跳过校验"; fi
  rm -rf "$VER_DIR"; mkdir -p "$VER_DIR"
  tar xzf "$TMP/fire.tar.gz" -C "$VER_DIR" --strip-components=1
  LI_BIN="$(find "$VER_DIR" -path '*/stage0-bin/li-*' -type f | head -1 || true)"
  [ -n "$LI_BIN" ] || { echo "火种包中未找到 stage0-bin/li-* 种子二进制"; exit 1; }
  mkdir -p "$VER_DIR/bin"; mv "$LI_BIN" "$VER_DIR/bin/li"; chmod +x "$VER_DIR/bin/li"
  printf '%s\n' "$VER" > "$VER_DIR/VERSION"
  # 火种包中带 SRC.tar.gz：解出源码树，便于以后直接用 li 构建 li / 离线重建
  if [ -f "$VER_DIR/SRC.tar.gz" ]; then
    mkdir -p "$VER_DIR/src"
    tar xzf "$VER_DIR/SRC.tar.gz" -C "$VER_DIR/src"
    [ -e "$VER_DIR/src/libs" ] || ln -sfn stdlib "$VER_DIR/src/libs"
  fi
fi

mkdir -p "$INSTALL_ROOT" "$BINDIR"
ln -sfn "$VER_DIR" "$INSTALL_ROOT/current"
ln -sfn "$INSTALL_ROOT/current/bin/li" "$BINDIR/li"
if [ -n "$CUR_TAG" ] && [ "$CUR_TAG" != "$TAG" ]; then
  echo "已升级 li：$CUR_TAG → $TAG"
else
  echo "已安装 li $TAG"
fi
echo "安装位置：$VER_DIR（含火种包源码与阶段产物，可用于 li 自举/离线重建）"
echo "可执行链接：$BINDIR/li"
case ":$PATH:" in *":$BINDIR:"*) ;; *) echo "提示：把 $BINDIR 加入 PATH：export PATH=\"$BINDIR:\$PATH\"";; esac
