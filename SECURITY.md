> English | [中文](SECURITY.zh.md)

# Security Policy

## Supported Versions

Only the latest development version on `main` (`0.3.x-dev`) is maintained; security backports to released `v0.1.x` are considered case by case.

## Reporting a Vulnerability

Do not disclose unfixed vulnerabilities in public issues. Use GitHub Security Advisory (private vulnerability reporting) or email maintainer `li63050a` with affected version/commit, reproduction steps or PoC, impact assessment, and optional fix suggestion.

We confirm within 3 business days and publicly credit reporters after a fix is released if desired.

## Scope

- Compiler/native runtime memory safety and incorrect code generation
- `unsafe` policy (`forbid/warn/allow`) bypass and audit report forgery
- Native backend ELF/Mach-O/object validation flaws
- Repository or CI secrets, credentials, and supply-chain issues

**Audit note**: the repository must not contain real secrets/tokens/private data. If you find suspected credentials, report privately and do not copy or spread them.
