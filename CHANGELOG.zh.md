> [English](CHANGELOG.md) | 中文

# 变更记录

本项目遵循语义化版本。每个发布版本需同时归档源码、stage0 种子、SHA256SUMS、签名与火种包。

## 未发布（0.3.0-dev 自动化补全）

- 新增 `li.release.toml` / `scripts/preflight.sh`：版本与工具链集中锁定（Rust 1.101.0、Python 3.12），CI 严格校验。
- 新增 `scripts/bootstrap_chain.sh`、`scripts/backup.sh`、`scripts/oneclick.sh`、`scripts/release.sh`、`install.sh`：一键构建/自举/备份/发行，支持用户目录多版本安装。
- 新增 GitHub Actions：`release.yml` 发布火种包/源码包/SHA256SUMS；`backup.yml` 每周备份火种包 artifact。
- 修复 CI 工作流非法键；CI 锁定工具链并启用 `--locked`。
- 火种包补齐 `install.sh`、`li.release.toml`、`stdlib` 与 `libs` 兼容链接；`release.sh`/`backup.sh` 生成原生 stage1 ELF 并打入火种包。

## [0.3.0-dev]（未发布，M3 自举施工段）

### 新增
- li 自举前端 `compiler/li-front`：词法器、语法分析器、LASM 发射器，与 Rust 种子逐字节差分。
- 前端包模式：读取 `li.toml` 依赖闭包与 `src/` 子模块，生成多模块 AST 束并整体发射。
- 发射器扩面：`enum/match`、`&mut`、`impl`、结构体字面量/字段、数组/下标、`f64` 字面量与算术/比较/复合赋值、`as` 转换、`__str_ord` O(1) 字符码点原语、`__panic` never 语义、数组元素赋值。
- 多 Crate Workspace：拆分 `li-ast`/`li-lexer`/`li-parser`/`li-astdump`/`li-tomlkit`。
- 公开仓库文档与治理骨架：双许可证、BOOTSTRAP、贡献/安全/行为准则、CI 与模板。

### 纯原生迁移
- 完成纯原生迁移：全部旧非原生编译器模块、目标、命令与脚本均已移除。
- `li run` / `li test` 改为编译 x86-64 原生 ELF64 并在独立进程中执行。
- 补齐全部内建原语的原生运行时（格式化、环境/文件/时间/TCP、测试钩子）；x86-64 通过 System V 栈传参支持超过 6 个参数。
- 文档中英文双语（默认英文 + `.zh.md`），源码注释中英双语。

## [0.2.1-M2-seed]（种子编译器）
- x86-64 ELF64 原生后端、AArch64 Mach-O 后端与模拟器、统一对象层、LIR 优化器、官方库 14 个、目标注册表 80 项。
