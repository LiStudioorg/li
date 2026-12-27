# stage1 自举产物（M3 阶段二续作）

- `li-front.stage1.lasm`：由 li 发射器（经种子 VM 运行 `compiler/li-front/src/main.li` 包模式）生成，46193 行 / 787936 字节，与种子反汇编同源。
- `li-front.stage1.libc`：`li asm` 链接产物，209 函数 / 224558 字节。
- 验证：stage1 编译 `examples/hello.li` 与 `emit_corpus` 7 例共 8/8 输出/退出码与种子一致；stage1 包模式成功解析 li-front 自身源码（1,276,613 字节 AST 束）。
- 未完成：stage1→stage2→stage3 完整哈希一致实跑；命令见 `BOOTSTRAP.md` 与 `python3 scripts/selfhost_check.py --full`。
