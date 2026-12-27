> [English](BOOTSTRAP.md) | 中文

# BOOTSTRAP · 构建与自举恢复手册

本文件说明如何从零构建 li，以及如何用「源码 + stage0 种子 + 火种包」在干净机器上恢复。

## 1. 工具链与宿主

- 宿主：Linux x86-64（已实测）；Rust 1.101.0 / Cargo 1.101.0（见 `toolchain.lock`），仅 std，无第三方 Rust 依赖
- 辅助脚本：Python 3.12（仅标准库）
- 已实现目标：`x86_64-unknown-linux-gnu`（ELF64，静态无 libc）、`aarch64-apple-darwin`（Mach-O，自研模拟器验证）

## 2. 干净机器重建 stage0

```bash
git clone https://github.com/LiStudioorg/li.git && cd li
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml
LI=compiler/bootstrap/target/release/li
$LI version
$LI run examples/hello.li
```

Workspace 目标目录由 `.cargo/config.toml` 固定为 `compiler/bootstrap/target`，产物路径为 `compiler/bootstrap/target/release/li`。

## 3. 质量门禁

```bash
bash scripts/run_all_tests.sh          # 全量门禁（构建/测试/差分/负例/原生）
$LI test                               # 27 文件 / 68 测试函数（需 TCP 服务端口）
python3 scripts/selfhost_check.py      # 原生 stage1 词法差分检查
```

## 4. 自举链

- **stage0**：Rust 种子编译器 `li`（`compiler/bootstrap`）。
- **stage1（原生 ELF）**：由种子直接编译 `compiler/li-front/src/main.li`：

```bash
bash scripts/bootstrap_chain.sh
# 等价于：
$LI build compiler/li-front/src/main.li -O0 --target x86_64-unknown-linux-gnu   -o build/selfhost/stage1_x86_64
```

- 归档二进制：`bootstrap/stage1/li-front.stage1.x86_64` 与 `SHA256SUMS`。
- **stage2 / stage3**：待完成。`compiler/li-front` 目前仍只输出 LASM，不能输出 x86-64 ELF，因此原生 stage1 还不能自编译；`scripts/selfhost_check.py` 如实验证 stage1 词法输出与种子一致并提示 stage2 待实现。

## 5. 火种包（最小离线恢复包）

```text
fire-YYYYMMDD/
  SRC.tar.gz        # 当前源码快照（不含 target/build 缓存）
  STAGE0.tar.gz     # stage0 种子源码 + 叶子 crate
  stage0-bin/       # 可选：多平台 stage0 二进制
  bootstrap/stage1/ # 原生 x86-64 stage1 ELF 与 SHA256SUMS
  TESTS.tar.gz      # 测试与差分语料
  BOOTSTRAP.md      # 本手册
  build.sh / toolchain.lock / VERSION / 许可证
  SHA256SUMS        # sha256sum -c SHA256SUMS 校验
  git.bundle        # 完整仓库单文件（git clone git.bundle）
```

## 6. 从火种包恢复（干净机器）

```bash
tar xzf fire-YYYYMMDD.tar.gz && cd fire-YYYYMMDD
sha256sum -c SHA256SUMS
git clone git.bundle li && cd li
tar xzf ../SRC.tar.gz
tar xzf ../TESTS.tar.gz
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml
./compiler/bootstrap/target/release/li run examples/hello.li
bash scripts/run_all_tests.sh
```

无 Git 时也可直接解压 `SRC.tar.gz` 与 `STAGE0.tar.gz` 到空目录，配合 `build.sh` 重建。

## 7. 版本兼容矩阵与保留策略

| 编译器 | 可编译源码 | 备注 |
|---|---|---|
| `0.2.1-M2-seed`（stage0） | 当前 li 子集 | Rust 种子；**永久保留，不删除** |
| 原生 stage1 x86-64 | `compiler/li-front` 词法/语法 | 由 `scripts/bootstrap_chain.sh` 重建并归档哈希 |

原则：源码是火种，stage0 是火种；保留任何还能编译当前源码的旧版本；每次 release 更新火种包、SHA256SUMS、签名与 git.bundle。

## 8. 签名发布与自动化

- 提交要求：作者 `li63050a <li63050@foxmail.com>`，提交必须 GPG/SSH 签名。
- 发布：`sha256sum` 清单 + 对 SHA256SUMS 的分离签名（如 `gpg --detach-sign`），不提交私钥或 token。
- 版本与工具链集中在 `li.release.toml` 与 `VERSION`；`scripts/preflight.sh` 校验，CI 设置 `STRICT_TOOLCHAIN=1`。
- 一键入口：`./install.sh --script <build|hello|test|preflight|selfhost|bootstrap|fire|backup|release-dryrun>` 或 `bash scripts/oneclick.sh <cmd>`。
- 自举链：`bash scripts/bootstrap_chain.sh` 生成并归档原生 x86-64 stage1，并通过词法冒烟比对。
- 备份：`bash scripts/backup.sh --out dist` 生成 `fire-YYYYMMDD.tar.gz`（含源码、stage0、测试、原生 stage1、git.bundle、SHA256SUMS）。
- 自动发行：`.github/workflows/release.yml` 构建 stage0、跑全量门禁、生成火种包/源码包与 Release；`.github/workflows/backup.yml` 每周上传火种包 artifact（保留 90 天）。
- 用户安装/升级：`install.sh` 安装最新版本到 `~/.local/li/versions/<tag>`，更新 `~/.local/li/current` 与 `~/.local/bin/li`。
