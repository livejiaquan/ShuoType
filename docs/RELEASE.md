# ShuoType macOS 發行手冊

## 發布的內容

每一版的 GitHub Release 有四個檔案，都由 `release.yml` 在 GitHub Actions 上產生：

| 檔案 | 用途 |
|---|---|
| `ShuoType_<版本>_aarch64.dmg` | 第一次安裝用 |
| `ShuoType_<版本>_aarch64.dmg.sha256` | 核對 dmg 沒有損毀或被替換 |
| `ShuoType_<版本>_aarch64.app.tar.gz` | App 內更新下載的檔案 |
| `latest.json` | App 內更新讀取的版本資訊，內含更新檔的簽章 |

ShuoType 不加入 Apple Developer Program（2026-10-20 決定），所以下載版沒有經過 Apple 公證。每一版都用同一張自簽憑證「ShuoType Code Signing」簽章，macOS 因此把新舊版認成同一個 App。使用者會遇到的情況：

| | 第一次安裝 | 之後更新 |
|---|---|---|
| macOS 擋下、要按「仍要打開」 | 要一次 | App 內更新不用。自己重新下載 dmg 安裝要再一次 |
| 輔助使用、麥克風授權 | 要 | 不用重新授權 |
| 鑰匙圈詢問登入密碼（有儲存雲端服務金鑰才會遇到） | 不會 | 每次更新後再一次 |

第一列和第三列要換成 Apple Developer ID 簽章並公證才會消失，見最後的〈選用：Developer ID 簽章＋公證〉。只有 Apple Silicon 的預編版本，Intel Mac 需要自行從原始碼建置。

## 第一次設定

只需要做一次。做完之前 `release.yml` 會在一開始就停下，並指出缺哪一項。

1. 在 `desktop/` 執行 `bash scripts/release-keys.sh`。它會在 `~/.shuotype-release/` 產生兩把金鑰，並把可以公開的兩個值（憑證指紋、更新公鑰）寫進 `desktop/src-tauri/tauri.release.conf.json`：

   | 檔案 | 內容 |
   |---|---|
   | `codesign.p12`、`codesign.password` | 程式碼簽章憑證與它的密碼 |
   | `updater.key`、`updater.password` | 更新簽章的私鑰與它的密碼 |
   | `codesign.cert.pem`、`codesign.sha1`、`updater.key.pub` | 公開的部分，留著對照 |

2. 把 `~/.shuotype-release/` 整個資料夾備份到密碼管理器。這兩把金鑰遺失的後果見〈金鑰〉。
3. 照腳本最後印出的四行指令，把金鑰放進 GitHub Actions secrets：`CODESIGN_CERTIFICATE`、`CODESIGN_CERTIFICATE_PASSWORD`、`TAURI_SIGNING_PRIVATE_KEY`、`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。
4. 提交 `desktop/src-tauri/tauri.release.conf.json`。
5. 到 GitHub 的 Actions 頁手動執行 `release`，確認試跑通過（見〈試跑〉）。

## 發布一個版本

發布前先確認：

- 要發布的 commit 在 `main` 上，CI 通過。
- `desktop/src-tauri/tauri.conf.json`、`desktop/src-tauri/Cargo.toml`、`desktop/package.json` 三處版本一致。
- `CHANGELOG.md` 的 `[Unreleased]` 已經改成這一版的版號與日期。
- 自己用這個 commit 建置的 App 實際用過：聽寫、翻譯、改寫各一次。
- bundle identifier 仍是 `io.github.livejiaquan.shuotype`。改了 macOS 會把它當成新的 App，使用者要全部重新授權。

步驟：

1. 建立並推送與版本完全相符的 tag，例如版本 `0.1.1` 只能用 `v0.1.1`。`release` workflow 會建立一個草稿 Release，並標成 pre-release。
2. 檢查全新安裝。從草稿頁下載 dmg，在乾淨的 Mac 或新的使用者帳號照 README 的〈安裝〉走一次：打開、首次設定、聽寫一次。
3. 在草稿頁按 Publish，pre-release 保持勾選。這時 Releases 頁看得到這一版，但已安裝的使用者還不會收到，因為 App 只讀最新的正式版。
4. 檢查 App 內更新。在裝著上一版的 Mac 上先結束 ShuoType，再用下面的指令啟動，讓它改讀這一版的更新資訊：

   ```bash
   open -a ShuoType --env SHUOTYPE_UPDATE_FEED=https://github.com/livejiaquan/ShuoType/releases/download/v<版本>/latest.json
   ```

   到「設定 → 關於」按「檢查更新」，再按「更新並重新啟動」。重新啟動後確認版本號正確，而且不用重新授權就能聽寫。這個環境變數只接受本 repo 的 Release 附檔，更新檔一樣要通過簽章驗證。第一個公開版沒有上一版可以更新，跳過這一步。
5. 都沒問題後編輯這個 Release，取消勾選 pre-release，並設為 latest。已安裝的使用者會在一天內看到更新提示，手動按「檢查更新」則馬上看到。

## 修 bug

1. 從 `main` 開分支修正，並補上會抓到這個問題的測試。
2. 開 PR，等 CI 通過後合併。
3. 把版本加一個修補號（例如 `0.1.1` 改成 `0.1.2`），更新 `CHANGELOG.md`。
4. 照〈發布一個版本〉走完全部步驟。

已經發布的版號不重複使用，也不移動已經推送的 tag。

## 發布後發現問題

- **還沒取消 pre-release**：已安裝的使用者都還沒收到。把這個 Release 刪除或改回草稿，修好後用下一個版號重新發布。
- **已經設為 latest**：先把這個 Release 改回 pre-release，最新的正式版會退回上一版，還沒更新的使用者不會再收到這一版。已經更新的人不會被降回舊版，因為 App 只接受比自己新的版本，所以要盡快發下一個修補版。

## 試跑

在 GitHub 的 Actions 頁選 `release`，按 Run workflow 並選擇分支。試跑會照樣編譯、簽章並執行全部檢查，產生的四個檔案放在這次執行的 artifact `release-dmg`（保留 7 天），不會建立 Release，使用者不受影響。第一次設定金鑰之後、或改過 `release.yml` 之後，先試跑一次再推 tag。

## 流程做的檢查

`release.yml` 分成兩個 job。建置的 job 只有唯讀權限，checkout 也不保留 token。另一個 job 是唯一能寫入 Release 的，它不 checkout、不安裝任何相依套件，只下載前一個 job 的檔案並建立草稿。

建置的 job 依序：

1. 確認三處版本一致（推 tag 時還要等於 tag）、發布設定已填入金鑰、四個 secrets 都在。
2. 編譯。這一步拿不到任何金鑰，相依套件的建置腳本都在這裡執行。
3. 把憑證匯入暫存鑰匙圈，確認它就是 `tauri.release.conf.json` 釘住的那一張。
4. 打包並簽章。只有這一步拿得到更新簽章的私鑰。
5. 驗證 App：架構、最低系統版本 11.0、麥克風用途說明與 entitlement、沒有非系統的動態函式庫、簽章身分是釘住的憑證、主程式與錄音膠囊都開啟 hardened runtime。
6. 驗證更新檔：解開後是同一個簽好的 App、版本正確、簽章對得上 App 內建的更新公鑰，然後才寫出 `latest.json`。
7. 打包 dmg 並計算 SHA256。

workflow 裡的 GitHub Actions 都固定到完整 commit SHA。更新 action 版本時要重新查核上游 commit，不退回浮動 tag。

## App 內更新怎麼運作

- 只有 `release.yml` 編出的版本能在 App 內更新，因為更新公鑰與更新資訊的網址是在建置時由 `tauri.release.conf.json` 加進去的。自行建置的版本只會提示有新版，並打開下載頁。
- App 每天最多一次讀取 `https://github.com/livejiaquan/ShuoType/releases/latest/download/latest.json`，可以在「設定 → 關於」關閉。草稿與 pre-release 不會被讀到。
- 按下「更新並重新啟動」才會下載。下載的檔案先用 App 內建的公鑰驗證簽章，通過才替換現有的 App，接著等手上的聽寫結束後重新啟動。
- App 必須放在可以寫入的位置（通常是「應用程式」資料夾）。直接從 dmg 執行時無法更新，App 會請使用者先把它拖進「應用程式」。

## 金鑰

| 金鑰 | 用途 | 遺失的後果 |
|---|---|---|
| 程式碼簽章憑證 | 簽 App，讓 macOS 把每一版認成同一個 App | 換新憑證後，使用者更新完要重新授權輔助使用與麥克風一次 |
| 更新簽章私鑰 | 簽更新檔，App 用內建的公鑰驗證 | 已安裝的 App 不再接受之後的更新，使用者要自己下載 dmg 安裝新版 |

- 私鑰、憑證與密碼只放在密碼管理器和 GitHub Actions secrets，不寫入 repo、workflow、issue 或建置記錄。
- 憑證效期 20 年。不要重新產生，憑證一換就等於換了身分。
- 更新檔的下載位置固定在這個 repo 的 Release。更新私鑰外流時，對方還需要能把檔案放上這個 repo 才能冒名發更新，但仍然要馬上更換金鑰。

### 更換金鑰

只在金鑰遺失或外流時做：

1. 把 `tauri.release.conf.json` 的 `pubkey` 與 `signingIdentity` 改回 `UPDATER_PUBKEY_NOT_SET`、`RELEASE_CERT_SHA1_NOT_SET`。
2. 執行 `bash scripts/release-keys.sh <新資料夾>`，備份後更新四個 secrets。
3. 發布新版，並在 Release 說明與 README 寫明：舊版無法在 App 內更新到這一版，要手動下載 dmg 安裝。如果換的是憑證，還要說明更新後需要重新授權一次。

## 選用：Developer ID 簽章＋公證（`release-notarized.yml`）

若之後取得 Apple Developer ID，可以用這支手動觸發的流程產生經過公證的候選檔。它不會因為推送 tag 自動執行，沒有設定 secrets 時也不影響上面的發布。它只上傳 Actions artifact，不建立 GitHub Release，也還不會產生 App 內更新用的檔案。正式改用 Developer ID 時，要把它的簽章與公證步驟併進 `release.yml`。憑證換了，使用者更新後要重新授權一次。

Apple ID、公證密碼與簽章身分只注入實際需要的步驟，不放在 job 層級的環境變數。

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

從版本相符的 tag 手動執行 `release-candidate-notarized`、選擇目標架構後，workflow 會編譯對應架構的 `mic_indicator`、建立 `.app` 與 `.dmg`、完成 Developer ID 簽章與 Apple 公證，再驗證：

- `ShuoType.app/Contents/MacOS/mic_indicator` 存在且可執行，架構與選項一致
- app 與 sidecar 的最低 macOS 版本為 11.0
- main app 與 sidecar 都有 hardened runtime，且沒有 get-task-allow、disable-library-validation、allow-jit 或 unsigned executable memory entitlement
- app 深層簽章、sidecar 簽章與 Gatekeeper assessment 通過
- app 與 DMG 的 notarization ticket 可被 `stapler` 驗證

## 本機開發簽章與 TCC

開發者可自行在 `desktop/` 手動執行 `bash scripts/dev-signing-identity.sh`，一次建立 login keychain 內的自簽程式碼簽章身分 **ShuoType Dev**。腳本會匯入憑證與私鑰，並新增使用者層級、僅限 codeSign 的信任；macOS 可能要求解鎖或授權。私鑰與隨機 p12 密碼只在權限受限的暫存目錄，退出時刪除。建置流程絕不執行這個建立腳本。

之後 `npm run tauri build -- --bundles app`（以及 `npm run tauri bundle`）會在非 CI 的 macOS 上唯讀查詢有效身分；僅找到一個 ShuoType Dev 時，將它的 SHA-1 指紋透過 `APPLE_SIGNING_IDENTITY` 交給 Tauri，讓主程式與 sidecar 使用同一張憑證簽章。不存在、查詢失敗或同名身分不唯一時保留 Tauri 的原行為；需要指定時自行設定 `APPLE_SIGNING_IDENTITY`。已有該環境變數、使用 `--config`／`-c` 或 CI 時不覆寫簽章選擇；`ci.yml` 用 ad-hoc 簽章，`release.yml` 用發布憑證，`release-notarized.yml` 用 Developer ID。

請保留同一張憑證及私鑰、bundle identifier `io.github.livejiaquan.shuotype` 與安裝路徑。固定簽章身分讓重編後的 designated requirement 保持穩定，供 macOS TCC 辨識；從既有 ad-hoc 簽章第一次切換時仍可能需要重新授權。不要反覆刪除／重建憑證。請用真正的 `.app` 產物驗證麥克風與輔助使用權限在兩次重編後仍有效；腳本語法與 wrapper 單元測試不能取代這個原生驗收。ShuoType Dev 僅供本機開發，和發布用的「ShuoType Code Signing」是不同的憑證，自行建置的 App 不能在 App 內更新成下載版。
