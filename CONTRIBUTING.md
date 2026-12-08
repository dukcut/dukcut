# Contributing to dukcut

Thanks for your interest in contributing to dukcut.

## Before you start

- For bugs, search existing issues first and include a minimal project JSON, the exact command you ran, and `dukcut --version`.
- For new features or format changes, open an issue to discuss the design before investing time in a large pull request.

## Setting up and running checks

Follow [docs/building.md](docs/building.md) to install system dependencies (FFmpeg headers, `clang`, `nasm`, and a font such as `fonts-dejavu-core`) and build the workspace.

Before opening a pull request, make sure every check CI runs passes locally:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
scripts/smoke-test.sh target/debug/dukcut
shellcheck install.sh skills/install.sh scripts/*.sh
```

And for the TypeScript SDK:

```bash
cd sdk/typescript
bun install --frozen-lockfile
bun run build
bun run typecheck
DUKCUT_BIN=$PWD/../../target/debug/dukcut bun test
DUKCUT_BIN=$PWD/../../target/debug/dukcut node --test test/node.mjs
```

## Things to keep in sync

- **Project format or edit ops** (`crates/dukcut-core/`): update `sdk/typescript/src/types.ts` (verified by `sdk/typescript/test/schema.test.ts`), the matching page in `docs/`, and `skills/dukcut/references/`.
- **`--json` command answers** (`crates/dukcut-cli/src/output.rs`): update `sdk/typescript/src/results.ts`.
- **CLI commands or flags**: update `sdk/typescript/src/index.ts`, `docs/commands.md`, and `skills/dukcut/`.
- **Agent skill files** (`skills/dukcut/`): list added or removed files in `FILES` in `crates/dukcut-cli/src/commands/skills.rs`.
- **Render cache & piece keys**: anything that changes rendered pixels or audio must be reflected in the piece key (`crates/dukcut-engine/src/pieces.rs`) or sound key (`crates/dukcut-engine/src/mix.rs`).
- **CPU compositor output**: `crates/dukcut-render/tests/golden.rs` hashes every public primitive; only re-bless with `DUKCUT_BLESS=1 cargo test -p dukcut-render --test golden` when an output change is intentional.

## Pull requests

- Keep PRs focused on one change and include tests covering the new behavior or bug fix.
- AI-assisted contributions are welcome, provided you have reviewed, understood, and tested every change yourself.

## Licensing and CLA

dukcut is dual-licensed under **GNU AGPL-3.0** ([LICENSE](LICENSE)) and a commercial license. Before a pull request can be merged, contributors must sign our [Contributor License Agreement](CLA.md) (CLA). When you open your first pull request, an automated check will prompt you to confirm acceptance with a comment.
