# 变更记录（Changelog）

本项目遵循语义化版本。每个发布版本需同时归档源码、stage0 种子、SHA256SUMS、签名与火种包。

## 未发布（0.3.0-dev 自动化补全）

- 新增 `li.release.toml` / `scripts/preflight.sh`：版本与工具链集中锁定（Rust 1.101.0、Python 3.12），CI 严格校验。
- 新增 `scripts/bootstrap_chain.sh`、`scripts/backup.sh`、`scripts/oneclick.sh`、`scripts/release.sh`、`install.sh`：一键构建/自举/备份/发行，Release 火种包安装与自动升级（用户目录多版本布局）。
- 新增 GitHub Actions：`release.yml` 自动发布火种包/源码包/SHA256SUMS 到 Release；`backup.yml` 每周自动备份火种包 artifact。
- 修复 CI 工作流非法键导致启动失败；CI 锁定工具链并启用 `--locked`。
- 火种包 `SRC` 补齐 `install.sh`、`li.release.toml`、`stdlib` 与 `libs` 兼容链接；`release.sh`/`backup.sh` 自动先跑 stage0→stage1→stage2 并把最新 stage1/stage2 产物打进火种包。

## [0.3.0-dev]（未发布，M3 自举施工段）

### 新增
- li 自举前端 `compiler/li-front`：词法器、语法分析器、字节码发射器，与 Rust 种子逐字节差分。
- 前端包模式：读取 `li.toml` 依赖闭包与 `src/` 子模块，生成多模块 AST 束并整体发射。
- 发射器扩面：`enum/match`、`&mut`、`impl`、结构体字面量/字段、数组/下标、`f64` 字面量与算术/比较/复合赋值、`as` 转换、`__str_ord` O(1) 字符码点原语、`__panic` never 语义、数组元素赋值。
- 多 Crate Workspace：拆分 `li-ast`/`li-lexer`/`li-parser`/`li-astdump`/`li-tomlkit`。
- 公开仓库文档与治理骨架：双许可证、BOOTSTRAP、贡献/安全/行为准则、CI 与模板。

### 性能与修复
- VM：Unicode 字符边界缓存（短串直算、热点长串缓存），`str.clone` 共享不可变 Rc，显著加速前端；`__sys_read_file/write_file` 返回类型修复。

## [0.2.1-M2-seed]（种子编译器）
- x86-64 ELF64 原生后端、AArch64 Mach-O 后端与模拟器、统一对象层、LIR 优化器、官方库 14 个、目标注册表 81 项。
