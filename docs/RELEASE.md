# ShuoType macOS 發行手冊

## 目前的發布方式：未公證的 Apple Silicon dmg（`release.yml`）

ShuoType 不加入 Apple Developer Program（2026-10-20 決定），公開下載是 **ad-hoc 簽章、未經 Apple 公證** 的 Apple Silicon dmg，附 SHA256。使用者第一次打開時 macOS 會擋下，README「下載與第一次打開」教怎麼放行。整個流程不需要任何 Apple secrets。

1. 確認 `desktop/src-tauri/tauri.conf.json`、`desktop/src-tauri/Cargo.toml` 與 `desktop/package.json` 的版本一致；bundle identifier 維持 `io.github.livejiaquan.shuotype`（改了 macOS 會把它當成新 App，使用者要重新授權）。
2. 更新 `CHANGELOG.md`，建立並推送與版本完全相符的 tag，例如版本 `0.1.0` 只能用 `v0.1.0`。
3. `release` workflow 在 `macos-26`（arm64）上：檢查 tag＝版本 → `npm run tauri build -- --target aarch64-apple-darwin --bundles app`（`APPLE_SIGNING_IDENTITY="-"`，即 ad-hoc 簽章，麥克風 entitlement 照樣簽入）→ 驗證架構、最低系統 11.0、麥克風用途說明與 entitlement、沒有非系統動態函式庫 → 用 `hdiutil` 打包 `ShuoType_<版本>_aarch64.dmg` 與 `.sha256`，上傳成 Actions artifact。這個建置 job 只有唯讀權限，checkout 也不保留 token；接著另一個 job（只有它能寫入，不 checkout、不裝相依套件）下載這兩個檔案、核對 SHA256，建立 **草稿＋預覽版（pre-release）** GitHub Release 並上傳。
4. 維護者到 GitHub Releases 下載草稿裡的 dmg，在乾淨的 Mac（或新的使用者帳號）照 README 走一次：打開 → 首次設定 → 聽寫一次。沒問題再按 Publish。

注意：

- App 內的更新檢查查的是 `releases/latest`，GitHub 的這個 API **不回傳預覽版**。只要最新一版還勾著 pre-release，舊版使用者就不會收到「有新版本」提示；要讓提示出現，發布時取消勾選 pre-release。
- ad-hoc 簽章每次編譯都不同，macOS 會把新版當成不同的程式：更新後要重新授權「輔助使用」，鑰匙圈也會再問一次密碼。README 已寫明。
- Intel Mac 目前沒有預編版本，需要自行從原始碼建置。

## 選用：Developer ID 簽章＋公證（`release-notarized.yml`）

若之後取得 Apple Developer ID，可用這支手動觸發（workflow_dispatch）的流程產生經公證的候選檔。它不會因推送 tag 自動執行，沒有設定 secrets 時也不影響上面的未公證發布。它只上傳 Actions artifact，不建立 GitHub Release；公開與否由人工決定。

Workflow 內所有 GitHub Actions 都固定到完整 commit SHA；Apple ID、公證密碼與簽章 identity 只注入實際需要的檢查、憑證匯入或 build step，不放在 job-level environment。更新 action 版本時要重新查核 upstream commit，不得退回浮動 tag。

外部必要條件：

- Apple Developer Program 帳號
- `Developer ID Application` 憑證（匯出為有密碼的 `.p12`）
- GitHub `release` environment，建議設定 required reviewers 並限制可部署的 tag
- 以下 GitHub Actions secrets：
  - `APPLE_CERTIFICATE`：`.p12` 的單行 base64
  - `APPLE_CERTIFICATE_PASSWORD`：匯出 `.p12` 時的密碼
  - `APPLE_SIGNING_IDENTITY`：完整的 Developer ID Application identity
  - `APPLE_ID`：公證使用的 Apple ID
  - `APPLE_PASSWORD`：該 Apple ID 的 app-specific password
  - `APPLE_TEAM_ID`：Apple Developer Team ID
  - `KEYCHAIN_PASSWORD`：只供 CI 暫存 keychain 使用的高強度隨機值

私鑰、憑證內容與密碼不得寫入 repo、workflow YAML、issue 或 build log。

從版本相符的 tag 手動執行 `release-candidate-notarized`、選擇目標架構後，workflow 會編譯對應架構的 `mic_indicator`、建立 `.app` 與 `.dmg`、完成 Developer ID 簽章與 Apple 公證，再驗證：

- `ShuoType.app/Contents/MacOS/mic_indicator` 存在且可執行，架構與選項一致
- app 與 sidecar 的最低 macOS 版本為 11.0
- main app 與 sidecar 都有 hardened runtime，且沒有 get-task-allow、disable-library-validation、allow-jit 或 unsigned executable memory entitlement
- app 深層簽章、sidecar 簽章與 Gatekeeper assessment 通過
- app 與 DMG 的 notarization ticket 可被 `stapler` 驗證

## 自動更新仍未啟用

目前專案沒有 updater public key，也沒有更新 endpoint；workflow 因此不會產生 `latest.json` 或 updater signature。等實際的公開下載位置與 key rotation／外洩處理流程定案後，再一次加入真實 public key、HTTPS endpoint 與 updater CI。私鑰只應存在於 release secrets，不能提交到 repo。

## 本機開發簽章與 TCC

開發者可自行在 `desktop/` 手動執行 `bash scripts/dev-signing-identity.sh`，一次建立 login keychain 內的自簽程式碼簽章身分 **ShuoType Dev**。腳本會匯入憑證與私鑰，並新增使用者層級、僅限 codeSign 的信任；macOS 可能要求解鎖或授權。私鑰與隨機 p12 密碼只在權限受限的暫存目錄，退出時刪除。建置流程絕不執行這個建立腳本。

之後 `npm run tauri build -- --bundles app`（以及 `npm run tauri bundle`）會在非 CI 的 macOS 上唯讀查詢有效身分；僅找到一個 ShuoType Dev 時，將它的 SHA-1 指紋透過 `APPLE_SIGNING_IDENTITY` 交給 Tauri，讓主程式與 sidecar 使用同一張憑證簽章。不存在、查詢失敗或同名身分不唯一時保留 Tauri 的原行為；需要指定時自行設定 `APPLE_SIGNING_IDENTITY`。已有該環境變數、使用 `--config`／`-c` 或 CI 時不覆寫簽章選擇；CI 與 `release.yml` 用 ad-hoc 簽章；`release-notarized.yml` 用 Developer ID。

請保留同一張憑證及私鑰、bundle identifier `io.github.livejiaquan.shuotype` 與安裝路徑。固定簽章身分讓重編後的 designated requirement 保持穩定，供 macOS TCC 辨識；從既有 ad-hoc 簽章第一次切換時仍可能需要重新授權。不要反覆刪除／重建憑證。請用真正的 `.app` 產物驗證麥克風與輔助使用權限在兩次重編後仍有效；腳本語法與 wrapper 單元測試不能取代這個原生驗收。ShuoType Dev 僅供本機開發，不提供 Developer ID、公證或公開散佈資格。
