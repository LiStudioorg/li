# li 语言

**简体中文** | [English](README.md)

**li** 是一门全链路自研的静态类型、编译型系统语言：不依赖 LLVM/MLIR，也不依赖任何第三方编译器库，自带词法/语法分析、类型与所有权检查、LIR 优化、AArch64 Mach-O 与 x86-64 ELF64 原生后端、自研汇编器/对象文件/链接器，以及用 li 自身编写的自举前端（`compiler/li-front`）。编译器已实现纯原生化：`li build`、`li run`、`li test` 直接从 li 源码经 LIR 生成原生 ELF64/Mach-O 可执行文件。

- **主仓库（唯一事实来源）：** <https://github.com/LiStudioorg/li>
- **备份仓库：** <https://gitea.com/LiStudioorg/li> · <https://codeberg.org/LiStudioorg/li>
- 官网：<https://listudioorg.github.io/li/> · 官方文档：<https://listudioorg.github.io/li/zh/docs/>
- 许可证：[MIT OR Apache-2.0](LICENSE)
- 文档入口：[docs/](docs/) · 自举与恢复：[BOOTSTRAP.md](BOOTSTRAP.zh.md)（English: [BOOTSTRAP.md](BOOTSTRAP.md)）
- 当前版本：`0.3.0-dev`（M3 自举施工段） · 路线图：[ROADMAP.md](ROADMAP.md)

## 5 分钟上手

环境要求：Rust 工具链（见 [toolchain.lock](toolchain.lock)）、Python 3（仅测试脚本）、Linux x86-64。零外部依赖。

```bash
git clone https://github.com/LiStudioorg/li.git && cd li
./build.sh

# 或者手动：
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --manifest-path compiler/bootstrap/Cargo.toml
LI=compiler/bootstrap/target/release/li

$LI version
$LI run examples/hello.li      # 你好，li 语言！
$LI run examples/fib.li        # 55 / 832040
$LI test                       # 语言/标准库测试
bash scripts/run_all_tests.sh  # 全量质量门禁
```

Hello world（`examples/hello.li`）：

```li
fn main() {
    __println("你好，li 语言！");
}
```

## 一键安装与升级（GitHub Releases）

安装脚本只从本仓库 **GitHub Releases** 获取火种包，默认装最新版本，全部位于用户目录（默认 `~/.local`，不写系统目录）：

```bash
curl -fsSL https://raw.githubusercontent.com/LiStudioorg/li/main/install.sh -o install.sh
bash install.sh                      # 获取最新 Release；已有旧版自动升级
bash install.sh --version v0.3.0-dev # 手动指定版本
bash install.sh --force              # 同版本强制重装
bash install.sh --script test        # 一键执行仓库脚本（在源码仓库内）
```

- 安装布局：`~/.local/li/versions/<tag>/`（火种包 + `src/` 源码树 + `bin/li`），`~/.local/li/current` 指向当前版本，`~/.local/bin/li` 为稳定入口。
- 版本以 Release tag 与 `VERSION` / `li.release.toml` 为准；CI 用 `scripts/preflight.sh` 严格校验工具链版本（Rust 1.101.0、Python 3.12）与 `Cargo.lock`，避免版本漂移。
- 网络受限时可在仓库内 `bash install.sh --from-source` 从源码构建安装；日常升级仍走 Release。

## 目录结构

```text
li/
├── Cargo.toml               # Cargo 多 Crate Workspace
├── crates/                  # 拆出的叶子 crate：li-ast / li-lexer / li-parser / li-astdump / li-tomlkit
├── compiler/
│   ├── bootstrap/           # Rust 种子编译器 stage0（crate li-seed，bin li）
│   └── li-front/            # li 语言自举前端（lexer / parser / emitter / 包模式）
├── runtime/                 # 原生运行时说明与内建原语索引
├── stdlib/                  # 标准库/官方库（li 编写；libs -> stdlib 兼容链接）
├── targets/                 # 目标注册表（CPU/GPU/NPU/...）
├── tests/                   # 语言测试、端到端测试、负例
├── examples/                # 可运行示例
├── docs/                    # 架构、语言规范、后端、验收报告
├── scripts/                 # 构建、差分、自举与质量门禁脚本
├── bootstrap/               # stage0 种子索引与恢复说明
├── toolchain.lock           # 宿主工具链锁
├── build.sh / Makefile
└── .github/                 # CI、Issue/PR 模板
```

Workspace crate：`li-seed`（驱动/语义/原生后端）、`li-ast`、`li-lexer`、`li-parser`、`li-astdump`、`li-tomlkit`。构建产物仍输出到 `compiler/bootstrap/target/release/li`（见 `.cargo/config.toml`），保证脚本路径稳定。

## 语言与后端能力

| 能力 | 状态 |
|---|---|
| 词法/语法、静态类型、移动语义与借用检查、`unsafe(id,reason,invariant)` 三档审计 | ✅ |
| `struct`、数组、`enum`/`match`、`&mut` 局部独占借用、`impl` 方法与关联函数、`const` | ✅ |
| LIR 优化器 v1（常量折叠、代数化简、跳转简化、DCE） | ✅ 默认 `-O1` |
| 纯原生编译链（`li build`/`run`/`test` → 原生 ELF64/Mach-O） | ✅ |
| AArch64 汇编器 → Mach-O → 自研链接器（`aarch64-apple-darwin`，自研模拟器交叉验证） | ✅ |
| x86-64 编码器 → ELF64 → 自研链接器（`x86_64-unknown-linux-gnu`，宿主机直接执行） | ✅ |
| li 自举前端：词法/语法/LASM 发射器；原生 x86-64 stage1 ELF 已通过词法差分样例 | 🚧 M3 施工中（stage2 所需原生 x86-64 发射器待实现） |
| 其余目标（GPU/NPU/DSP/FPGA/移动/裸机等 78 个） | 已登记未实现（如实报错） |
| 泛型/trait/闭包/带负载 enum 等 | ⏳ 见 ROADMAP |

## 自举与备份

自举链与离线恢复步骤见 [BOOTSTRAP.md](BOOTSTRAP.md)；种子编译器源码与构建锁见 `compiler/bootstrap/`、`bootstrap/`、`toolchain.lock`。每次发布同时归档源码、stage0 种子、SHA256SUMS 与 git.bundle 火种包。

## 贡献与安全

- 贡献指南：[CONTRIBUTING.md](CONTRIBUTING.md)
- 行为准则：[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
- 漏洞报告：[SECURITY.md](SECURITY.md)
- 变更记录：[CHANGELOG.md](CHANGELOG.md) · 路线图：[ROADMAP.md](ROADMAP.md)
