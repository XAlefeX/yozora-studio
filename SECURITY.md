# Security & Privacy Policy

## Privacy Architecture

- **Local-first storage:** Your library (`user_library.json.gz`), catalog cache, cover cache, and studio preferences are stored locally in your operating system's application data directory (`%APPDATA%\io.yozora.anime`).
- **Zero telemetry:** Yozora does not send analytics, crash reports, or user tracking data to any server.
- **Cloud credentials:** OAuth tokens and optional API keys you enter in Settings stay on your machine. Portable backups exported to files, cloud providers, or the Kotlin Mobile LAN Sync API automatically strip local OAuth tokens and secrets before serialization.

## Reporting a Vulnerability

If you discover a security issue (for example, credential exposure, path traversal in CBZ/protocol handlers, or command injection), please do **not** open a public issue with exploit details.

Instead, open a private security advisory via GitHub's **Security → Advisories → Report a vulnerability** tab on this repository so it can be fixed before public disclosure.
