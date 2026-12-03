# Security Policy

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues.

Instead, report them privately using one of these channels:

1. **GitHub Private Vulnerability Reporting** (preferred): open a private advisory from the repository's **Security** tab (`Security → Advisories → Report a vulnerability`).
2. **Email:** send details to `diegosanchez.dev018@gmail.com`.

Please include:
- A description of the vulnerability and its impact.
- Steps to reproduce (a minimal project JSON, input file, or command line).
- Your `dukcut --version` and platform/OS.

## Scope

Security reports are especially appreciated for:
- `dukcut fetch` URL handling, redirects, SSRF/private-network bypasses, or path traversal.
- Malformed project files or paths that escape the project directory.
- Crashes or memory safety issues triggered by untrusted media inputs (note that upstream FFmpeg vulnerabilities may also need to be reported to FFmpeg).

## Response

We aim to acknowledge reports within a few days and work with you on a fix before public disclosure.
