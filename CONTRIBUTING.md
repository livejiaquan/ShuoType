# Contributing to ShuoType

ShuoType is a pre-release macOS voice-dictation app. Keep pull requests focused and describe the user-visible problem, the change, and the verification you performed. For security reports, follow [SECURITY.md](SECURITY.md). Community participation follows [the Code of Conduct](CODE_OF_CONDUCT.md).

## Prerequisites and development

- macOS with Xcode Command Line Tools (`xcode-select --install`).
- Rust stable.
- Node.js 20.19+ on the 20.x line, or 22.12+ (the manifest range is `^20.19.0 || >=22.12.0`).
- CMake: `brew install cmake`.

From the repository root:

```sh
cd desktop
npm install
npm run tauri dev
```

Microphone access is needed for recording; Accessibility access is needed for hotkeys and text delivery. Grant permissions only when exercising the corresponding functionality. Download models explicitly through the app; setup must not download them automatically.

In development mode macOS attributes Accessibility access to the terminal app that launched `npm run tauri dev`, not to ShuoType, so grant it to your terminal.

A fresh clone (or a new worktree) does not include the generated `desktop/src-tauri/binaries/mic_indicator-*` sidecar. `npm run tauri dev` and `npm run build` build it for you; if you start with `cargo test`, `cargo clippy`, or `cargo run --example …` instead, the build script fails with a missing resource path. Run this from `desktop/` first:

```sh
npm run build:indicator
```

If the native build stops while looking for OpenSSL headers, set `CMAKE_DISABLE_FIND_PACKAGE_OpenSSL=TRUE` (CI does the same; ShuoType does not use llama.cpp's HTTPS download).

## Checks and verification

From `desktop/`:

```sh
npm test
npm run lint
```

From `desktop/src-tauri/`:

```sh
cargo test --lib
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
```

Run checks appropriate to the change and report their actual outcomes and any environment limitations. For user-visible changes, inspect the rendered UI and representative states and check for blocking console/log errors; a successful build or live process alone is insufficient. Synthetic UI fixtures do not establish native microphone, hotkey, or cross-app delivery acceptance.

**Never play audio or synthesize global keyboard events in tests.** Use `say -o` to write an audio file, `transcribe_file` to process it, or mocks. Do not play generated audio through speakers or drive global shortcuts. For example, from `desktop/src-tauri/`, process an existing test WAV with `cargo run --example transcribe_file /path/to/test.wav`. Tests must not download models automatically or send real data to a paid/cloud provider without explicit authorization.

## Product constraints for every pull request

- Never automatically download models. Require the user's explicit action and consent.
- Keep audio and context on the machine by default. Sending either to a cloud provider requires explicit per-provider consent covering the data sent; optional screen-context sharing needs its own consent.
- Never read `AXSecureTextField` content.
- A failed polish operation must always fall back to the raw dictation text; LLM failures must not prevent dictation delivery.
- Keep API keys in macOS Keychain, never in repository files or configuration JSON. Do not include secrets or real dictation history in fixtures, screenshots, issues, or logs attached to a PR.

## Documentation and commits

Read [docs/SPEC.md](docs/SPEC.md), the technical source of truth, before changing architecture or product behavior. [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) maps the implementation; [CHANGELOG.md](CHANGELOG.md) records user-visible changes, and planned work is tracked in GitHub Issues. Update relevant documentation with behavior changes. Release procedures live in [docs/RELEASE.md](docs/RELEASE.md).

Use atomic commits with the repository's `type: summary` style, for example `fix: preserve dictation after provider timeout` or `docs: clarify setup requirements`. Keep summaries specific. Do not add AI attribution trailers such as `Co-Authored-By` or `Generated with`.

UI copy is currently Traditional Chinese only; internationalization is planned. Keep new UI copy consistent with the existing language and terminology.

## 繁體中文摘要

開發需要 macOS、Rust stable、Node 20.19+（20.x）或 22.12+，並以 `brew install cmake` 安裝 CMake。在 `desktop/` 執行 `npm install`、`npm run tauri dev`；新 worktree 若缺少 `mic_indicator-*`，先跑 `npm run build:indicator`。

依修改範圍執行上述前端測試／lint、Rust 單元測試／fmt／Clippy；介面改動要實際檢查畫面與錯誤紀錄。測試絕不播放音訊或合成全域按鍵，改用 `say -o` 寫檔、`transcribe_file` 或 mock。

PR 必須保留：模型不自動下載、音訊／上下文外送需各服務明確同意、不讀取安全輸入欄位、整理失敗退回原始聽寫文字，以及金鑰不落 JSON。規格以 `docs/SPEC.md` 為準，並更新架構／進度相關文件。Commit 採原子化 `type: summary`，不加 AI 署名；目前介面文案統一繁體中文，國際化仍在規劃中。
