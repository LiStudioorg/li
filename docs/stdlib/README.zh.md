> [English](README.md) | 中文

# 标准库文档

标准库源码位于 [`stdlib/`](../../stdlib)（`libs -> stdlib` 为兼容链接），全部由 li 编写，按大类组织：

| 大类 | 库 |
|---|---|
| core | base、error、mem |
| sys | fs、process |
| io | console |
| net | tcp |
| ai | tensor、nn、grad |
| test | unit |
| build | link |
| platform | abi、target |

每个库包含 `li.toml`、`src/mod.li`、`tests/`、`targets.toml`、`audit/unsafe.toml`。接口与治理规则见 `docs/08-官方库与包管理.md`。
