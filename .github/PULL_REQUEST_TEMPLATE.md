## Summary

<!-- Briefly describe what this PR changes and why. -->

## Related issue

<!-- Closes #... (if applicable) -->

## Checklist

- [ ] `cargo fmt --all --check` and `cargo clippy --workspace --all-targets --locked -- -D warnings` pass
- [ ] `cargo test --workspace --locked` passes
- [ ] `scripts/smoke-test.sh` and `shellcheck` pass (if scripts or CLI changed)
- [ ] `sdk/typescript` types, `docs/`, and `skills/dukcut/` updated (if project format, `--json` output, or CLI changed)
- [ ] Tests added or updated for the change
