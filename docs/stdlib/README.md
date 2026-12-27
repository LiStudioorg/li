> English | [中文](README.zh.md)

# Standard Library Documentation

The standard library lives in [`stdlib/`](../../stdlib) (`libs -> stdlib` is a compatibility symlink), is written entirely in li, and is organized by category:

| Category | Libraries |
|---|---|
| core | base, error, mem |
| sys | fs, process |
| io | console |
| net | tcp |
| ai | tensor, nn, grad |
| test | unit |
| build | link |
| platform | abi, target |

Each library contains `li.toml`, `src/mod.li`, `tests/`, `targets.toml`, and `audit/unsafe.toml`. See `docs/08-官方库与包管理.md` for interfaces and governance.
