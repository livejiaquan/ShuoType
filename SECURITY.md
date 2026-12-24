# Security policy

## Supported versions

ShuoType is pre-release software maintained by a single maintainer, [livejiaquan](https://github.com/livejiaquan). Security fixes target only the latest `main` and the latest release, when one exists. Older commits and releases are not supported.

## Report a vulnerability privately

Use this repository's [GitHub private vulnerability-reporting form](https://github.com/livejiaquan/ShuoType/security/advisories/new) (Security → Advisories → Report a vulnerability). Do not disclose vulnerabilities in public issues or pull requests. Availability of the private reporting form depends on the repository's GitHub settings; those settings are not established by this policy.

Describe the affected version/commit, macOS version, prerequisites, reproducible steps, expected impact, and a minimal example with synthetic data. Never include API keys, access tokens, dictation history, or private screen contents. Coordinate disclosure through the private report.

The maintainer aims to acknowledge reports within seven days and provide a triage update within fourteen days. These are best-effort targets, not a service-level guarantee; response and fix times depend on severity and maintainer availability.

## Scope and trust boundaries

In scope: the macOS desktop app, its macOS Keychain integration, model download integrity, and outbound requests to user-chosen speech-to-text (STT) and language-model (LLM) providers. Consent bypasses, secret exposure, and unintended data transmission are relevant reports.

Processes running as the same macOS user are trusted. ShuoType does not claim to isolate secrets or data from a compromised user account or malicious same-user software. The bundled WebView is treated as same-origin trusted application code, with a production Content Security Policy (CSP) and explicit Tauri capabilities restricting its access. It is not a sandbox for untrusted web content.

Cloud providers receive the audio, text, and optional context the user has consented to send. Their retention and processing are governed by their own terms and settings. Reports about ShuoType exceeding consent are in scope; vulnerabilities solely within a provider's service should be reported to that provider.

## What we already do

These statements describe the checked-in implementation and release configuration, not an independent security audit or verification of any particular distributed binary.

- Store provider API keys in macOS Keychain rather than configuration JSON. STT and HTTP LLM requests authenticate through HTTP headers (for example, `Authorization` or `xi-api-key`).
- Apply a production CSP whose script policy falls back to `default-src 'self'`, without permission for inline scripts. Inline styles are allowed. No separate development CSP is configured (`devCsp` is null), so development builds use the same policy.
- Render application UI without `innerHTML` or `dangerouslySetInnerHTML` in the current frontend source.
- Route browser opening through backend commands for predefined provider/settings destinations and a validated URL within this repository's GitHub Releases path. The WebView is not granted a general-purpose opener permission.
- Pin catalog model downloads to SHA-256 digests and verify integrity in the model downloader.
- Pin all external GitHub Actions in the current workflows to full commit SHAs.
- Publish release downloads as **not notarized** Apple Silicon DMGs with a SHA-256 checksum, signed with the project's own self-signed certificate (the same one for every release), built by the tag-triggered `release.yml` workflow on GitHub-hosted runners and staged as draft pre-releases for manual publication.
- Sign in-app update archives with a separate update key. The app downloads an update only when the user asks for it, only from this repository's GitHub Releases, and installs it only after verifying the signature against the public key built into the app. Signing keys are available only to the packaging step of the release workflow, not to the step that compiles dependencies. Verify the checksum before opening. An optional, manually triggered workflow (`release-notarized.yml`) can produce Developer ID signed and notarized candidates once signing credentials exist. See [the release guide](docs/RELEASE.md).
- Create and repair private configuration/history/recording files under `~/.shuotype/` with mode `0600` and their private directories with mode `0700` on macOS.

## 繁體中文摘要

ShuoType 尚在預發行階段，只維護最新 `main` 與最新發行版。漏洞請使用本儲存庫的 [GitHub 私密漏洞回報表單](https://github.com/livejiaquan/ShuoType/security/advisories/new)，不要開公開 issue，也不要附上 API 金鑰、聽寫歷史或私人畫面內容。維護者盡力於七天內確認收到、十四天內提供初步處理進度，無法保證時限。

範圍包括桌面程式、Keychain、模型下載及使用者選擇的 STT／LLM 外送請求。同一 macOS 使用者的程序與同源 WebView 屬信任範圍；WebView 另受正式版 CSP 與 Tauri 權限限制。雲端服務會收到使用者同意外送的資料，其後續處理由服務商條款規範。公開下載為以專案固定自簽憑證簽章、未經 Apple 公證的 Apple Silicon dmg，附 SHA256，由 GitHub Actions 依 tag 建置成草稿後人工發布。上述防護以原始碼與發行流程設定為依據，不代表每個散佈檔均已獨立驗收。
