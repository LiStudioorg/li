# BOOTSTRAP · 构建与自举恢复手册

本文件说明如何从零构建 li，以及如何用「源码 + stage0 种子 + 火种包」在干净机器上恢复。

## 1. 工具链与宿主

- 宿主：Linux x86-64（已实测）；Rust 1.101.0 / Cargo 1.101.0（见 `toolchain.lock`），仅 std，无第三方 Rust 依赖
- 辅助脚本：Python 3.12（仅标准库）
- 已实现目标：`bytecode`（VM，一等）、`x86_64-unknown-linux-gnu`（ELF64，静态无 libc）、`aarch64-apple-darwin`（Mach-O，模拟器验证）

## 2. 干净机器重建 stage0

```bash
git clone https://github.com/LiStudioorg/li.git && cd li
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --manifest-path compiler/bootstrap/Cargo.toml
LI=compiler/bootstrap/target/release/li
$LI version
$LI run examples/hello.li
```

Workspace 目标目录由 `.cargo/config.toml` 固定为 `compiler/bootstrap/target`，因此产物路径始终是 `compiler/bootstrap/target/release/li`。

## 3. 质量门禁

```bash
bash scripts/run_all_tests.sh          # 全量门禁（构建/测试/差分/负例）
$LI test                               # 27 文件 68 测试函数
python3 scripts/selfhost_check.py      # M3 自举闭环检查（见 §4）
```

## 4. 自举链 stage0 → stage1 → stage2 → stage3

- **stage0**：Rust 种子编译器 `li`（`compiler/bootstrap`）。
- **stage1**：用 stage0 构建 li 前端 `compiler/li-front`（种子 `li build`），或由已完成的 li 发射器产出 LASM 后 `li asm`。自举前端支持包模式：

```bash
LI_FRONT_PKG=compiler/li-front LI_ROOT=$PWD LI_FRONT_CMD=lasm \
  $LI run compiler/li-front/src/main.li --policy allow > build/stage1.lasm
$LI asm build/stage1.lasm -o build/stage1.libc
```

- **stage2**：用 stage1 编译 li 前端源码自身得到 `stage2.lasm` / `stage2.libc`。
- **stage3**：用 stage2 再编译一次，比较 stage2 与 stage3 的 `.lasm`/`.libc` 哈希一致，并运行差分测试集。

> 当前状态：M3.3d 发射器已支持多模块包模式与前端源码所需语法子集；stage1/stage2/stage3 闭环见 `scripts/selfhost_check.py` 与 `docs/18-M3阶段二验收报告.md`。每次改动前端后必须重跑。

## 5. 火种包（最小离线恢复包）

火种包结构（`fire-YYYYMMDD/`）：

```text
fire-YYYYMMDD/
  SRC.tar.gz        # 当前源码快照（不含 target/build 缓存）
  STAGE0.tar.gz     # stage0 种子源码 + 叶子 crate
  stage0-bin/       # 可选：多平台 stage0 二进制
  build.sh          # 一键重建脚本
  toolchain.lock    # 工具链版本锁
  TESTS.tar.gz      # 测试与差分语料
  BOOTSTRAP.md      # 本手册
  VERSION
  LICENSE / LICENSE-MIT / LICENSE-APACHE
  SHA256SUMS        # sha256sum -c SHA256SUMS 校验
  git.bundle        # 完整仓库单文件（git clone fire.git.bundle）
```

## 6. 从火种包恢复（干净机器）

```bash
tar xzf fire-YYYYMMDD.tar.gz && cd fire-YYYYMMDD
sha256sum -c SHA256SUMS
git clone git.bundle li && cd li
tar xzf ../SRC.tar.gz
tar xzf ../TESTS.tar.gz
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --manifest-path compiler/bootstrap/Cargo.toml
./compiler/bootstrap/target/release/li run examples/hello.li
bash scripts/run_all_tests.sh
```

无 Git 时也可直接解压 `SRC.tar.gz` 到空目录，配合 `STAGE0.tar.gz` 与 `build.sh` 重建。

## 7. 版本兼容矩阵与保留策略

| 编译器 | 可编译源码 | 备注 |
|---|---|---|
| `0.2.1-M2-seed`（stage0） | M1/M2 + M3 前端子集 | Rust 种子；**永久保留，不删除** |
| li 自举 stage1/stage2 | `compiler/li-front` 当前版 | 随 M3 完成度更新记录哈希 |

原则：源码是火种，stage0 是火种；不要只留最新二进制。保留任何还能编译当前源码的旧版本；每次 release 更新火种包、SHA256SUMS、签名与 git.bundle。

## 8. 签名发布

- 提交要求：作者 `li63050a <li63050@foxmail.com>`，提交必须 GPG/SSH 签名。
- 发布：`sha256sum` 清单 + 对 SHA256SUMS 的分离签名（如 `gpg --detach-sign`），与火种包一起归档。
- 用户密钥请离线备份；不要提交任何私钥或 token。

## 9. 恢复演练

建议每季度用火种包在干净机器重建一次 hello world + 全量测试；每半年从 stage0 全量重建最新版并记录哈希与耗时。联系人：仓库维护者 `li63050a`。


## 7. 自动化构建、备份与发行

- 版本与工具链集中在 `li.release.toml` 与 `VERSION`（当前 `0.3.0-dev`；Rust 1.101.0、Python 3.12）；`scripts/preflight.sh` 负责校验，CI 设置 `STRICT_TOOLCHAIN=1` 严格失败。
- 一键入口：`./install.sh --script <build|hello|test|preflight|selfhost|bootstrap|fire|backup|release-dryrun>`，或直接 `bash scripts/oneclick.sh <命令>`。
- 自举链：`bash scripts/bootstrap_chain.sh` = Rust stage0 → stage0 编译 li 前端 stage1 → stage1 自编译 stage2（`--verify` 追加 stage3 比对）。
- 火种包/备份：`bash scripts/backup.sh --out dist` 会先确保 stage0→stage1→stage2 自举链产物，再生成 `fire-YYYYMMDD.tar.gz`（含源码、stage0、tests、`bootstrap/stage1`、`bootstrap/stage2` 产物、git.bundle、SHA256SUMS）并附 `.sha256`。
- 自动发行：推送 `v*` 标签触发 `.github/workflows/release.yml`，严格预检 → 构建 stage0 → 全量门禁 → `scripts/release.sh --dry-run` 生成火种包/源码包/SHA256SUMS → 自动创建 GitHub Release。每周一 `.github/workflows/backup.yml` 自动生成并上传火种包 artifact（保留 90 天）。
- 用户安装/升级：`install.sh` 默认从 GitHub Release 拉取最新火种包，解压到 `~/.local/li/versions/<tag>`，检测到旧版自动切换 `current` 与 `~/.local/bin/li`；`--version` 可指定版本。
