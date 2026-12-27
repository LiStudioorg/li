## 变更说明
- 做了什么，为什么？

## 验证
- [ ] `cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml` 通过
- [ ] `bash scripts/run_all_tests.sh` 全绿
- [ ] 涉及自举前端时 `python3 scripts/selfhost_check.py` 通过
- [ ] 同步更新中英文文档/notes/todo/计数

## 风险与兼容性
- 是否影响自举链/目标兼容矩阵？
