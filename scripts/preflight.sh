#!/usr/bin/env bash
# 构建前预检：校验版本配置、工具链版本、Cargo.lock 与关键路径，防止版本漂移导致构建失败。
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
python3 - <<'PY'
import sys, subprocess, tomllib, pathlib
cfg = tomllib.loads(pathlib.Path('li.release.toml').read_text())
ver = cfg['project']['version']
vfile = pathlib.Path('VERSION').read_text().strip() if pathlib.Path('VERSION').exists() else ''
assert vfile == ver, f'VERSION({vfile}) 与 li.release.toml({ver}) 不一致'
rustc = subprocess.check_output(['rustc','--version'], text=True).split()[1]
cargo = subprocess.check_output(['cargo','--version'], text=True).split()[1]
want_r = cfg['toolchain']['rust']; want_c = cfg['toolchain']['cargo']
print(f'[preflight] project={cfg["project"]["name"]} version={ver} rustc={rustc} cargo={cargo}')
strict = __import__('os').environ.get('STRICT_TOOLCHAIN') == '1'
if not rustc.startswith(want_r):
    msg = f'rustc {rustc} != 锁定 {want_r}'
    if strict: raise SystemExit('[preflight][失败] ' + msg)
    print(f'[preflight][警告] {msg}（CI 将严格失败；本地可继续但可能不可复现）')
if not cargo.startswith(want_c):
    msg = f'cargo {cargo} != 锁定 {want_c}'
    if strict: raise SystemExit('[preflight][失败] ' + msg)
    print(f'[preflight][警告] {msg}')
for p in ['Cargo.toml','Cargo.lock','compiler/bootstrap/Cargo.toml','compiler/li-front/src/main.li','.cargo/config.toml']:
    assert pathlib.Path(p).exists(), f'缺少关键文件 {p}'
print('[preflight] OK')
PY
