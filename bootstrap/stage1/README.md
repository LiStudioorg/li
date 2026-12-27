# Native stage1 archive

> English | [中文](README.zh.md)

- `li-front.stage1.x86_64`: x86-64 ELF executable compiled directly by the Rust seed from `compiler/li-front/src/main.li`.
- It runs lexer/parser natively; its emitter still targets LASM only, so native stage1 → stage2 bootstrap is not complete yet.
- Verify: `sha256sum -c SHA256SUMS`
