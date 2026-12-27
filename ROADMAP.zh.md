> [English](ROADMAP.md) | 中文

# 路线图

## M1（已完成）：最小可用原生编译器
词法/语法/类型/所有权、LIR、AMD64/AArch64 原生后端、CLI 与测试框架。

## M2（已完成）：原生后端与语言增量
x86-64 ELF64 后端、统一对象层、LIR 优化器、`const`、`enum/match`、`&mut`、`impl`、分支敏感移动、官方库与目标注册表、完整原生运行时与端到端纯原生编译链。

## M3（进行中）：自举
- [x] li 词法器/语法/LASM 发射器与种子逐字节差分
- [x] 多模块包模式、f64/数组下标/内建原语等发射面补齐
- [x] 由 li-front 原生编译出 x86-64 ELF stage1 并通过词法差分样例
- [ ] li-front 原生 x86-64 发射器，使 stage1 可产出 stage2
- [ ] stage2/stage3 原生自举产物哈希一致（`scripts/selfhost_check.py`）

## M4（规划）：多目标与生态
- 更多已登记目标原生后端覆盖聚合/f64/结构体
- 包管理、中英文标准库文档站点、泛型/trait/闭包/带负载 enum
- 可复现构建、SBOM、签名发布
