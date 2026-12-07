## Summary
- Briefly explain what this pull request changes and why.

## Verification
- [ ] `npm run build` passes with 0 errors
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` passes with 0 warnings
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml --lib` passes
- [ ] Tested manually in Light and Dark themes (if UI changed)
- [ ] Confirmed no personal paths, tokens, or backup files were added
