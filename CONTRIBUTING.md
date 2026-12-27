# 贡献指南

感谢参与 li 语言！请先阅读 [README.md](README.md)、[BOOTSTRAP.md](BOOTSTRAP.md) 与 [docs/](docs/)。

## 开发流程

1. Fork 仓库并在新分支开发（不要直接向 `main` 推送）：`git switch -c feat/your-topic`
2. 构建种子编译器：`cargo build --release --manifest-path compiler/bootstrap/Cargo.toml`
3. 本地验证：`bash scripts/run_all_tests.sh`（必须全绿）；涉及自举前端时再跑 `python3 scripts/selfhost_check.py`
4. 提交信息使用祈使句并说明动机；提交需签名：`git commit -S -m "feat: ..."`
5. 发起 Pull Request 到 `main`，填写 PR 模板，至少 1 位维护者审查 + CI 通过后合并。

## 编码约定

- Rust 仅使用标准库，不新增第三方依赖；`#![deny(warnings)]` 保持零警告。
- li 源码只使用当前语言子集；错误信息统一简体中文并带 `文件:行`。
- 新增语法/内建/后端能力时同步补充：测试、`docs/`、`notes.md`、`todo.md` 及门禁计数。
- 不提交 `build/`、`target/`、`.li-cache/`、二进制与任何密钥/token/个人数据。

## 报告问题

使用 `.github/ISSUE_TEMPLATE/` 中的模板；安全问题请走 [SECURITY.md](SECURITY.md)，不要公开提交可利用细节。
