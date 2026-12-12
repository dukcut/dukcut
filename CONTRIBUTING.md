# Contributing to dukcut

Thanks for your interest in contributing to dukcut.

## Before you start

- For bugs, search existing issues first and include a minimal project JSON, the exact command you ran, and `dukcut --version`.
- For new features or format changes, open an issue to discuss the design before investing time in a large pull request.

[Build dependencies](docs/building.md) · [CI checks](.github/workflows/ci.yml) · [Pull request template](.github/PULL_REQUEST_TEMPLATE.md)

[Engine test registration and archive rules](scripts/check-repository.py) · [SDK schema parity](sdk/typescript/test/schema.test.ts) · [CPU golden outputs](crates/dukcut-render/tests/golden.rs)

## Pull requests

- Keep PRs focused on one change and include tests covering the new behavior or bug fix.
- AI-assisted contributions are welcome, provided you have reviewed, understood, and tested every change yourself.

## Licensing and CLA

dukcut is dual-licensed under **GNU AGPL-3.0** ([LICENSE](LICENSE)) and a commercial license. Before a pull request can be merged, contributors must sign our [Contributor License Agreement](CLA.md) (CLA). When you open your first pull request, an automated check will prompt you to confirm acceptance with a comment.
