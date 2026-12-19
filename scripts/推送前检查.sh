#!/usr/bin/env bash
# 推送前检查：核对提交身份、SSH 签名配置、签名可验证性与远程地址
set -euo pipefail

cd "$(dirname "${BASH_SOURCE[0]}")/.."

FAILED=0
fail() {
    echo "检查失败：$*" >&2
    FAILED=1
}

EXPECTED_NAME="li63050a"
EXPECTED_EMAIL="li63050@foxmail.com"
EXPECTED_SIGNERS="/root/.ssh/allowed_signers"

USER_NAME="$(git config user.name || true)"
USER_EMAIL="$(git config user.email || true)"
SIGN_KEY="$(git config user.signingkey || true)"
SIGN_FORMAT="$(git config gpg.format || true)"
AUTO_SIGN="$(git config commit.gpgsign || true)"
ALLOWED="$(git config gpg.ssh.allowedSignersFile || true)"

[ "$USER_NAME" = "$EXPECTED_NAME" ] || fail "user.name 应为 '$EXPECTED_NAME'，实际为 '$USER_NAME'"
[ "$USER_EMAIL" = "$EXPECTED_EMAIL" ] || fail "user.email 应为 '$EXPECTED_EMAIL'，实际为 '$USER_EMAIL'"
[ "$SIGN_FORMAT" = "ssh" ] || fail "gpg.format 应为 ssh，实际为 '$SIGN_FORMAT'"
[ "$AUTO_SIGN" = "true" ] || fail "commit.gpgsign 应为 true，实际为 '$AUTO_SIGN'"
[ -n "$SIGN_KEY" ] || fail "未配置 user.signingkey"
[ -f "$SIGN_KEY" ] || fail "签名私钥不存在：$SIGN_KEY"
[ -f "$ALLOWED" ] || fail "allowedSigners 文件不存在：$ALLOWED"
[ "$ALLOWED" = "$EXPECTED_SIGNERS" ] || fail "allowedSignersFile 应为 $EXPECTED_SIGNERS，实际为 '$ALLOWED'"
if [ -f "$ALLOWED" ] && ! grep -q "$USER_EMAIL" "$ALLOWED"; then
    fail "allowedSigners 未包含 $USER_EMAIL"
fi

REMOTE_URL="$(git remote get-url origin 2>/dev/null || true)"
case "$REMOTE_URL" in
    git@github.com:*|ssh://git@github.com/*) ;;
    *) fail "origin 必须使用 SSH 地址，实际为 '$REMOTE_URL'" ;;
esac

# 规格草案仅在本地保留，不得被版本库跟踪
if git ls-files --error-unmatch "方案.md" >/dev/null 2>&1; then
    fail "方案.md 不允许提交到版本库"
fi

# 核对所有本地提交的签名
COMMITS="$(git rev-list --all 2>/dev/null || true)"
if [ -n "$COMMITS" ]; then
    while IFS= read -r C; do
        [ -n "$C" ] || continue
        if ! git verify-commit "$C" >/dev/null 2>&1; then
            fail "提交 $C 签名验证失败"
        fi
    done <<< "$COMMITS"
else
    echo "提示：当前仓库尚无提交，跳过提交签名验证。"
fi

# 检查 SSH 认证连通性（不修改远端）
SSH_OUT="$(timeout 20 ssh -T -o BatchMode=yes -o StrictHostKeyChecking=accept-new git@github.com 2>&1 || true)"
if echo "$SSH_OUT" | grep -q "successfully authenticated"; then
    echo "SSH 远端连通性：正常"
else
    fail "无法通过 SSH 认证访问 GitHub：$SSH_OUT"
fi

if [ "$FAILED" -ne 0 ]; then
    echo "推送前检查未通过，请修复以上问题。" >&2
    exit 1
fi
echo "推送前检查通过。"
