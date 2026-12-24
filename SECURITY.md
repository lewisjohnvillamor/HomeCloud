# Security Policy

## Supported Versions

HomeCloud is pre-1.0. Security fixes go to the latest release and `main` only.

## Reporting a Vulnerability

Do not publish exploit details in a public issue.

If the repository's **Security** tab offers **Report a vulnerability**, use it: the
report is private. If it does not, open an issue that says only that you have found
a security problem and would like a private way to send it.

A useful report includes:
- affected version/commit;
- impact;
- prerequisites;
- reproduction steps or proof of concept;
- suggested mitigation if known.

## Areas of Special Interest

- path traversal / symlink escape;
- cross-user or cross-library access;
- public share capability bypass;
- session/passkey/auth weaknesses;
- upload/download authorization;
- SSRF;
- stored/reflected XSS through filenames/metadata;
- parser/transcoder sandbox escapes;
- unsafe archive handling;
- secrets in logs/telemetry;
- denial of service through indexing/transcoding/AI/upload.

## Disclosure

Maintainers should acknowledge private reports, reproduce, assess severity, prepare a fix, and coordinate disclosure. Exact response-time promises should only be published once the project has maintainer capacity to meet them.
