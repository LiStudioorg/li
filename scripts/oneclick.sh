#!/usr/bin/env bash
# 一键指定脚本入口：./scripts/oneclick.sh <build|hello|test|preflight|selfhost|bootstrap|fire|backup|release-dryrun>
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
LI=compiler/bootstrap/target/release/li
cmd="${1:-build}"; shift || true
case "$cmd" in
  build) bash scripts/preflight.sh; cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml ;;
  hello) cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml >/dev/null; "$LI" run examples/hello.li ;;
  test) cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml >/dev/null; bash scripts/run_all_tests.sh ;;
  preflight) bash scripts/preflight.sh ;;
  selfhost) python3 scripts/selfhost_check.py "$@" ;;
  bootstrap) bash scripts/bootstrap_chain.sh "$@" ;;
  fire) bash scripts/make_fire_package.sh "$@" ;;
  backup) bash scripts/backup.sh "$@" ;;
  release-dryrun) bash scripts/release.sh --dry-run "$@" ;;
  *) echo "用法: $0 <build|hello|test|preflight|selfhost|bootstrap|fire|backup|release-dryrun> [参数]"; exit 2 ;;
esac
