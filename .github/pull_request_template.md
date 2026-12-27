## Description
- What changed and why?

## Verification
- [ ] `cargo build --release --locked --manifest-path compiler/bootstrap/Cargo.toml` passes
- [ ] `bash scripts/run_all_tests.sh` is green
- [ ] `python3 scripts/selfhost_check.py` passes when touching the self-hosted front end
- [ ] Docs/notes/todo/counts updated (bilingual docs and comments)

## Risk and Compatibility
- Does it affect the bootstrap chain or target compatibility matrix?
