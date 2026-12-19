#!/usr/bin/env bash
# “李”语言一键安装脚本（Linux / macOS）
# 从 GitHub Release 下载匹配当前平台与架构的二进制，默认安装到 ~/.li/bin，缓存目录为 ~/.li/缓存。
set -euo pipefail

仓库="${LI_REPO:-LiStudioorg/li}"
前缀="${LI_PREFIX:-$HOME/.li}"
版本="latest"
操作="安装"

用法() {
    cat <<'EOF'
用法：安装.sh [选项]

选项：
  --版本 <标签>     指定要安装的 Release 标签（例如 v0.1.0），默认 latest
  --目录 <路径>     安装前缀，默认 ~/.li（二进制安装到 <前缀>/bin）
  --升级            覆盖安装已存在的 李（与默认安装行为一致，兼容此开关）
  --卸载            卸载 <前缀>/bin/李 与 <前缀>/env.sh（保留缓存目录）
  --帮助            显示本帮助

环境变量：
  LI_PREFIX         覆盖默认安装前缀
  LI_REPO           覆盖 GitHub 仓库（默认 LiStudioorg/li）
  LI_DOWNLOAD_URL   可选：直接指定二进制下载 URL（覆盖 Release 拼接地址）
EOF
}

while [ $# -gt 0 ]; do
    case "$1" in
        --版本)
            [ $# -ge 2 ] || { echo "错误：--版本 需要参数" >&2; exit 64; }
            版本="$2"; shift 2 ;;
        --版本=*) 版本="${1#*=}"; shift ;;
        --目录)
            [ $# -ge 2 ] || { echo "错误：--目录 需要参数" >&2; exit 64; }
            前缀="$2"; shift 2 ;;
        --目录=*) 前缀="${1#*=}"; shift ;;
        --升级) 操作="安装"; shift ;;
        --卸载) 操作="卸载"; shift ;;
        --帮助|-h|--help) 用法; exit 0 ;;
        *) echo "错误：未知选项 '$1'" >&2; 用法 >&2; exit 64 ;;
    esac
done

if [ "$操作" = "卸载" ]; then
    rm -f "$前缀/bin/李" "$前缀/bin/李.exe" "$前缀/env.sh"
    echo "已卸载：$前缀/bin/李"
    echo "缓存目录保留在：$前缀/缓存（如需清理可手动删除）"
    exit 0
fi

系统="$(uname -s | tr '[:upper:]' '[:lower:]')"
架构="$(uname -m)"
case "$系统" in
    linux*) 系统="linux" ;;
    darwin*) 系统="macos" ;;
    *) echo "错误：不支持的平台 '$系统'" >&2; exit 1 ;;
esac
case "$架构" in
    x86_64|amd64) 架构="x86_64" ;;
    aarch64|arm64) 架构="aarch64" ;;
    *) echo "错误：不支持的架构 '$架构'" >&2; exit 1 ;;
esac

if [ "$版本" = "latest" ]; then
    标签="latest"
    下载地址="${LI_DOWNLOAD_URL:-https://github.com/$仓库/releases/latest/download/li-latest-$系统-$架构.tar.gz}"
    实际名称="li-latest-$系统-$架构.tar.gz"
else
    标签="$版本"
    下载地址="${LI_DOWNLOAD_URL:-https://github.com/$仓库/releases/download/$标签/li-$标签-$系统-$架构.tar.gz}"
    实际名称="li-$标签-$系统-$架构.tar.gz"
fi

临时目录="$(mktemp -d)"
清理() { rm -rf "$临时目录"; }
trap 清理 EXIT

echo "正在下载：$下载地址"
if command -v curl >/dev/null 2>&1; then
    curl -fL --retry 3 -o "$临时目录/$实际名称" "$下载地址"
elif command -v wget >/dev/null 2>&1; then
    wget -O "$临时目录/$实际名称" "$下载地址"
else
    echo "错误：需要 curl 或 wget 才能下载" >&2; exit 1
fi

tar -xzf "$临时目录/$实际名称" -C "$临时目录"
候选="$(find "$临时目录" -maxdepth 2 -type f -name '李' | head -1 || true)"
if [ -z "$候选" ]; then
    echo "错误：压缩包中未找到二进制文件 李" >&2; exit 1
fi

mkdir -p "$前缀/bin" "$前缀/缓存"
install -m 0755 "$候选" "$前缀/bin/李"

cat > "$前缀/env.sh" <<EOF
# 由 scripts/安装.sh 生成
export PATH="$前缀/bin:\$PATH"
export LI_CACHE_DIR="\${LI_CACHE_DIR:-$前缀/缓存}"
EOF

echo "已安装：$前缀/bin/李（版本：$标签）"
echo "默认缓存目录：$前缀/缓存"
echo "请执行以下命令启用：source \"$前缀/env.sh\""
if ! echo ":$PATH:" | grep -q ":$前缀/bin:"; then
    echo "提示：当前 PATH 尚未包含 $前缀/bin，重新打开终端或 source env.sh 后即可直接运行 '李 文件名.李'。"
fi
