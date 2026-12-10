# Security policy

## Supported versions

Weavr is alpha software. Only the latest release and the `main` branch receive fixes.

| Version | Supported |
|---|---|
| 1.3.x (latest) | ✅ |
| < 1.3 | ❌ |

## Reporting a vulnerability

Please **do not** open a public issue for security problems.

Report privately through [GitHub's private vulnerability reporting](https://github.com/PabloTheThinker/weavr/security/advisories/new), or by email to **pablo@vektraindustries.com** with "Weavr security" in the subject. Include the version or commit, your setup, and steps to reproduce.

You can expect an acknowledgement within a few days. Weavr is maintained by one person, so fixes may take longer; you will be kept informed and credited in the release notes unless you prefer otherwise.

## Things worth knowing

- **Stream keys** are stored in the system keyring (Secret Service) under the service name `weavr-stream-keys`, never in Weavr's config files. If no keyring is available, Weavr refuses to save the key rather than falling back to plain text.
- **The WebSocket control API** listens on `127.0.0.1` only and has **no authentication** yet. Any local process can control a running Weavr while the API is enabled (Settings › Control API). Turn it off if you don't use it.
- **Browser sources** run web content in WPE WebKit inside the Weavr process, without per-page profile isolation. Only add pages you trust.
