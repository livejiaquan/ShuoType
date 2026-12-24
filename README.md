<div align="center">

<img src="docs/images/icon.png" width="128" alt="ShuoType 圖示">

# ShuoType

**macOS 的開源語音輸入工具，為中文與中英夾雜的口述而設計。**

按住快捷鍵說話，放開後文字會貼到游標所在的位置。<br>
語音辨識可以完全在本機執行，也可以使用自己申請的雲端 API 金鑰。

**繁體中文** · [English](README.en.md) · [更新紀錄](CHANGELOG.md) · [隱私與資料去向](#隱私與資料去向)

[![下載 macOS 版](https://img.shields.io/badge/%E4%B8%8B%E8%BC%89-macOS%20%C2%B7%20Apple%20Silicon-4966e9?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/livejiaquan/ShuoType/releases)

[![最新版本](https://img.shields.io/github/v/release/livejiaquan/ShuoType?include_prereleases&style=flat-square&label=%E7%89%88%E6%9C%AC)](https://github.com/livejiaquan/ShuoType/releases)
[![macOS 11+](https://img.shields.io/badge/macOS-11%2B-555?style=flat-square)](#安裝)
[![MIT License](https://img.shields.io/badge/license-MIT-555?style=flat-square)](LICENSE)
[![沒有使用分析](https://img.shields.io/badge/%E4%BD%BF%E7%94%A8%E5%88%86%E6%9E%90-%E6%B2%92%E6%9C%89-555?style=flat-square)](#隱私與資料去向)

<br>

<img src="docs/images/demo.webp" width="900" alt="ShuoType 示範：在設定中調整辨識服務的順序，開啟「加入雲端服務」查看 Deepgram 的免費額度與資料用途，再到歷史紀錄展開一筆聽寫，資料收據顯示音訊送到 api.groq.com">

<sub>示範畫面使用實際介面與合成資料。</sub>

</div>

> [!NOTE]
> 目前是第一個公開預覽版。下載版只支援 Apple Silicon，且未經 Apple 公證，第一次開啟時需要到系統設定手動放行（見[安裝](#安裝)）。介面只有繁體中文，辨識與輸出固定為台灣華語。

<details>
<summary>目錄</summary>

- [使用方式](#使用方式)
- [特色](#特色)
- [功能](#功能)
- [安裝](#安裝)
- [首次設定](#首次設定)
- [隱私與資料去向](#隱私與資料去向)
- [已知限制](#已知限制)
- [常見問題](#常見問題)
- [回報問題](#回報問題)
- [相關專案](#相關專案)
- [從原始碼建置](#從原始碼建置)
- [開發](#開發)
- [致謝](#致謝)
- [授權](#授權)

</details>

## 使用方式

1. 按住 `fn`（🌐）開始錄音，螢幕下方會出現錄音膠囊。
2. 對著麥克風說話，中文和英文術語可以混著說。
3. 放開按鍵，辨識完成後會自動貼上文字。

文字會貼到游標所在的 App 與位置。免持錄音、取消、翻譯與改寫的操作方式列在[快捷鍵一覽](#快捷鍵一覽)。

## 特色

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/feature-services.webp" alt="設定裡的辨識服務清單：Groq、Google Gemini、本機 Whisper 由上往下依序使用">
      <h3>多家辨識服務，順序可以自訂</h3>
      本機 Whisper 固定排在最後作為備援。加入 Groq、Deepgram、Gemini 等雲端服務後，會依照你設定的順序使用。某一家額度用完、忙碌或金鑰有問題時，下一句會自動改用下一家。
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/feature-guide.webp" alt="「加入雲端服務」面板：展開 Deepgram，列出免費額度、要不要信用卡、資料用途與中文支援">
      <h3>加入服務前列出費用與資料用途</h3>
      加入面板會列出每一家的免費額度、是否需要信用卡，以及音訊是否會用於模型訓練，並附上官方頁面的連結。按下「加入」並確認之後，該服務才會收到音訊。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/feature-receipt.webp" alt="歷史紀錄展開一筆：原文、整理後的文字，以及資料收據寫著音訊送到 api.groq.com、文字送到 Gemini">
      <h3>每筆聽寫都有資料收據</h3>
      歷史紀錄會記下每一筆送出了哪些資料、送到哪個網域、花了多少時間。開啟 AI 整理時也會保留原文，按 <code>⌃⌘Z</code> 可以把貼上的內容換回原文。
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/feature-dictionary.webp" alt="字典頁：新增詞 Kubernetes，下面是 FedAvg、non-IID 等已加入的詞">
      <h3>個人字典</h3>
      把 FedAvg、non-IID、Kubernetes 這類專有名詞加入字典後，辨識時會參考這些詞。經常被聽錯的詞可以設定固定替換，例如把「派火炬」換成 PyTorch。
    </td>
  </tr>
</table>

## 功能

- **聽寫**：預設快捷鍵是 `fn`（🌐），按住說話，放開後貼上。快按一下會進入免持模式，說完再按一次結束。錄音中按 Esc 會取消並丟棄這段錄音。
- **辨識服務**：本機 Whisper 固定作為最後的備援，另外可以加入 ElevenLabs、Google Gemini、Groq、Deepgram、OpenAI、Mistral，並依自訂的順序使用。某一家額度用完、忙碌或金鑰有問題時，會自動換到下一家。
- **AI 整理**（選用，預設關閉）：刪除贅詞、改口時只保留最後的說法，並把口述的「第一、第二」排成清單。如果整理結果多出原文沒有的數字，或少了否定詞，就不採用整理結果，改貼原文。
- **翻譯與改寫**（選用）：按住 `⌃⌥T` 說中文，會貼上英文，目標語言可以改成日文、韓文等，共八種。先選取一段文字，再按住 `⌃⌥Space` 口述修改方式，就能改寫選取的內容。
- **字典**：加入 FedAvg、non-IID 這類專有名詞供辨識參考，或設定固定替換（例如把「派火炬」換成 PyTorch）。支援從 CSV、TXT 匯入。
- **貼上失敗時的處理**：如果游標位置改變或無法貼上，錄音膠囊會顯示「複製最後的轉錄」卡片。`⌃⌘V` 可以貼上上一筆結果，`⌃⌘Z` 可以把 AI 整理後的文字換回原文。

ShuoType 免費且開源（MIT）。雲端服務的費用由各家依你的方案計算。

## 安裝

**系統需求**：Apple Silicon（M 系列晶片）、macOS 11 以上（目前只在 macOS 26 實機測試過）。Intel Mac 沒有提供下載版，需要[從原始碼建置](#從原始碼建置)。

如果要在本機辨識，需要在首次設定時下載語音模型（不會自動下載）。最小的模型約 0.5 GB，最準確的 Large v3 約 3.1 GB，記憶體 12 GB 以下的 Mac 會推薦約 1.1 GB 的量化版。只使用雲端辨識則不需要下載模型。

1. 到 [Releases](https://github.com/livejiaquan/ShuoType/releases) 下載 `.dmg` 與同名的 `.sha256`。
2. （建議）在「終端機」確認檔案沒有損毀或遭到替換，顯示 `OK` 後再繼續：
   ```bash
   cd ~/Downloads && shasum -a 256 -c ShuoType_<版本>_aarch64.dmg.sha256
   ```
3. 開啟 dmg，把 ShuoType 拖進「應用程式」。
4. 第一次開啟時 macOS 會阻擋，因為這個 App 沒有經過需要付費的 Apple 公證。處理方式如下：
   - 雙擊 ShuoType，出現「無法打開」的提示時按「完成」。
   - 開啟「系統設定 → 隱私權與安全性」，捲到最下方，在 ShuoType 那一行按「仍要打開」，輸入登入密碼後再按一次「打開」。這個步驟只需要做一次。
   - 也可以在終端機執行 `xattr -dr com.apple.quarantine /Applications/ShuoType.app`，之後就能直接開啟。這個指令只會移除「從網路下載」的標記，請只對已確認 SHA256 的檔案執行。

### 權限

ShuoType 需要兩個系統權限：

- **麥克風**：用來錄音。
- **輔助使用**：用來接收快捷鍵、把文字貼到游標位置，以及確認游標所在的欄位。另外有兩個預設開啟、只在這台 Mac 上運作的功能也使用這個權限。「畫面詞彙」會在聽寫時讀取前景視窗的文字，挑出專有名詞協助辨識，內容只存在記憶體，不會送到雲端。「打字時提醒用語音」只計算按鍵次數，不記錄按了哪些鍵。兩者都可以在設定中關閉。

不需要螢幕錄影、相機或完整磁碟取用權限。密碼欄位一律不讀取。

### 更新

有新版時首頁會出現提示，按「更新並重新啟動」就會下載並安裝，不需要重新下載 dmg。也可以到「設定 → 關於」按「檢查更新」。更新後不用重新授權麥克風與輔助使用。

## 首次設定

開啟 App 後會直接進入首次設定，共有五個步驟：

1. **選擇服務**：加入雲端辨識服務，或下載本機模型。加入面板會列出各家的免費額度、是否需要信用卡、資料是否用於訓練，「取得金鑰」會連到官方頁面。下載模型前會先顯示檔案大小，按下後才開始下載。
2. **允許貼上**：授予「輔助使用」權限，授權後快捷鍵會自動啟用。如果清單裡已經勾選卻仍然無法使用，請展開「已勾選，還是不能用？」並依說明操作。
3. **確認收音**：確認麥克風音量條有反應。這一步不辨識、不保存，也不傳送音訊。
4. **試說一句**：點一下 App 內的練習框，按住快捷鍵說一句話，看到文字出現就完成。如果按鍵沒有反應，可以在這一步更換快捷鍵。
5. **AI 整理（選用）**：開啟 Gemini 整理，或直接完成設定。

**使用 `fn` 鍵之前**：請到「系統設定 → 鍵盤」，把「按下 🌐 鍵時」改成「不執行任何動作」，否則會跳出表情符號或系統聽寫。外接鍵盤經常沒有 fn 鍵，或 fn 的訊號不會傳給 macOS，這種情況請改用其他組合鍵（例如 `⌥⇧C`）。

### 快捷鍵一覽

| 操作 | 方式 |
|---|---|
| 聽寫 | 按住 `fn` 說話，放開後貼上 |
| 免持錄音（適合長段落） | 快按一下 `fn` 開始，說完再按一次，或點膠囊上的 ✓ |
| 取消錄音 | 錄音中按 Esc，這段錄音會被丟棄 |
| 翻譯（說中文、貼上英文） | 按住 `⌃⌥T` 說話 |
| 改寫選取的文字 | 先選取文字，按住 `⌃⌥Space` 口述修改方式（例如「改成正式一點」） |
| 重新貼上上一筆 | `⌃⌘V`，或從選單列的「最近聽寫」複製 |
| 換回 AI 整理前的原文 | `⌃⌘Z` |

所有快捷鍵都可以在「設定 → 一般」更改或停用。單次錄音最長 9 分鐘，最後一分鐘膠囊會顯示倒數。

## 隱私與資料去向

**預設狀態**：使用本機辨識，AI 整理關閉，除了下方的更新檢查之外不會連網。只有在你加入某個雲端服務，並在「加入」步驟確認之後，該服務才會收到資料。自動換手也只會換到你已經加入的服務。

**雲端辨識送出的資料**：放開快捷鍵後，記憶體中的錄音會直接送到你選擇的服務，不經過 ShuoType 的伺服器。本專案沒有伺服器，也不收集使用資料。送往 ElevenLabs、Deepgram、Groq 的音訊會先在本機壓縮成 Ogg Opus。如果你為該服務開啟了「字典詞彙」，字典裡的詞會一併送出。畫面文字、App 名稱與視窗標題都不會送出。

**預先連線**：為了縮短放開後的等待時間，ShuoType 會在開始錄音時（部分服務是在放開快捷鍵時），先與這次會用到的辨識服務和 AI 整理服務建立加密連線。這個連線不包含金鑰、錄音或文字，而且只會連到你已經加入的服務。因此即使按 Esc 取消錄音，該服務仍然看得到一次來自你 IP 的連線。使用本機辨識且沒有開啟 AI 整理時，不會建立這個連線。

| 服務 | 網域 | 備註 |
|---|---|---|
| ElevenLabs Scribe v2 | `api.elevenlabs.io` | 詞彙提示另外計費 |
| Google Gemini | `generativelanguage.googleapis.com` | 免費方案的內容可能用於改進 Google 產品。辨識與 AI 整理共用同一把金鑰 |
| Groq Whisper | `api.groq.com` | 免費方案每天最多 8 小時音訊、2,000 次 |
| Deepgram Nova-3 | `api.deepgram.com` | 每次請求都帶 `mip_opt_out=true`，不參加模型改進計畫 |
| OpenAI | `api.openai.com` | 尚未以真實金鑰測試 |
| Mistral Voxtral | `api.mistral.ai` | 尚未以真實金鑰測試。需要先儲值才能使用 API |

各家的資料留存與訓練政策以你的帳戶設定為準。加入服務時，介面會列出官方說明與連結。

**AI 整理、翻譯與改寫**：與語音辨識分開同意。AI 整理會送出辨識後的文字與前景 App 的類別（例如「聊天」「郵件」），不送出畫面文字。改寫會送出你選取的文字，上限 5,000 字。密碼管理器這類敏感 App 會整個略過。

### 儲存在這台 Mac 上的資料

- 歷史文字：存於 `~/.shuotype/history.jsonl`，預設永久保存。保存期限可以改為 30 天、7 天、24 小時或不保留，也可以隨時全部清除或逐筆刪除。
- 錄音：開啟歷史紀錄時，每段聽寫的音訊會存於 `~/.shuotype/recordings/`，最多保留 7 天、總量上限 200 MB，用途是在辨識失敗時重新辨識。按 Esc 取消的錄音不會保存。
- 畫面詞彙讀取的內容只存在記憶體，不寫入磁碟。設定、歷史與錄音的檔案權限為 0600，資料夾為 0700。
- API 金鑰存放在 macOS 鑰匙圈，不會寫入任何設定檔。
- 本機診斷記錄只包含狀態、耗時與錯誤類別，不含聽寫內容、音訊或金鑰，也不會自動上傳。

**更新檢查**：每天最多一次向 GitHub 讀取最新的正式版號，不會送出任何使用資料，可以在「設定 → 關於」關閉。有新版時只會在首頁提示，按下「更新並重新啟動」才會從這個專案的 Releases 下載。下載的檔案通過簽章驗證後才會安裝。

## 已知限制

- 介面與文件只有繁體中文。辨識與輸出固定為台灣華語、繁體中文。
- 只提供 Apple Silicon 下載版。Intel Mac 需要自行建置，而且沒有定期測試。
- 未經 Apple 公證，第一次開啟需要手動放行。之後在 App 內更新不用再放行，也不用重新授權「輔助使用」與麥克風。
- 有儲存雲端服務金鑰的話，每次更新後第一次使用時，鑰匙圈會再詢問一次登入密碼（輸入後請按「永遠允許」）。
- 只有從 Releases 下載的版本能在 App 內更新。自行建置的版本只會提示有新版。
- 只在 macOS 26 實機測試過，macOS 11–15 尚未實機驗證。
- 非 Apple 鍵盤經常收不到 `fn` 鍵，見[首次設定](#首次設定)。
- OpenAI、Mistral 辨識只通過自動化測試。Deepgram 輸出的標點比較少。Gemini 3.8 Flash 在發布前的測試多次逾時，建議使用預設的 3.5 Flash-Lite。翻譯與改寫尚未在多台機器上驗收。
- 外觀只有深色模式。

## 常見問題

**為什麼 macOS 顯示「無法驗證開發者」？**
因為 ShuoType 沒有經過 Apple 公證，公證需要每年付費的開發者帳號。程式碼全部公開，下載檔由 GitHub Actions 從公開的原始碼建置，並附上 SHA256。如果不想信任預先編譯的檔案，可以[自行建置](#從原始碼建置)。

**需要付費嗎？**
ShuoType 本身免費，本機辨識也不需要費用。雲端服務依各家方案計費，例如 Groq 免費方案每天最多 8 小時音訊、Deepgram 註冊贈送 US$200、Google Gemini 免費層有每日次數上限，實際內容以各家官網為準。

**和 Typeless、Wispr Flow 有什麼差別？**
操作方式相同，都是按住說話、放開貼上。差別在於 ShuoType 開源，可以完全在本機辨識，雲端服務使用你自己的金鑰並逐家同意，另外針對華語與中英混說做了調整。相對地，ShuoType 的設定步驟比較多、沒有 Apple 公證，目前只支援 macOS 與繁體中文介面。如果需要跨平台、純本機的開源工具，可以參考 [Handy](https://github.com/cjpais/Handy)。

## 回報問題

- 問題與建議請到 [Issues](https://github.com/livejiaquan/ShuoType/issues) 提出。App 側欄的「?」→「回報問題…」可以複製版本、系統資訊與診斷記錄，方便直接貼上，內容不包含聽寫文字、錄音與金鑰。
- 安全性問題請不要開公開的 issue，依 [SECURITY.md](SECURITY.md) 的方式私下回報。
- 想貢獻程式碼請先閱讀 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 相關專案

- [Handy](https://github.com/cjpais/Handy)：開源，支援 Windows、macOS、Linux，完全在本機辨識。
- [VoiceInk](https://github.com/Beingpax/VoiceInk)：macOS，本機辨識。原始碼公開，官網另外販售授權。
- [OpenWhispr](https://github.com/OpenWhispr/openwhispr)：開源、跨平台，支援本機辨識與自備金鑰的雲端辨識。
- [Hex](https://github.com/anomalyco/hex)：開源，支援 Mac、Windows、Linux，本機辨識。
- Typeless、Wispr Flow：商用服務，辨識在雲端進行。

和這些專案相比，ShuoType 針對華語與中英混說做了調整（輸出台灣繁體中文，英文術語不轉成中文），可以為多家雲端服務排定順序並在失敗時自動換手，每筆聽寫也都會留下資料收據。

## 從原始碼建置

需求：macOS 11 以上、Rust stable、Node 20.19 以上（或 22.12 以上）、Xcode Command Line Tools，以及 cmake（`brew install cmake`）。`npm run build` 會先檢查工具，並一次列出缺少的項目。

```bash
git clone https://github.com/livejiaquan/ShuoType && cd ShuoType/desktop
npm install
npm run tauri build
# 產物：src-tauri/target/release/bundle/macos/ShuoType.app（拖進「應用程式」）
```

第一次編譯會連同語音辨識引擎一起編譯，需要一段時間，建置資料夾會佔用數 GB。自行建置的 App 使用本機的臨時簽章，重新建置後 macOS 可能會要求重新授權「輔助使用」。如果要固定簽章身分，請參考 [docs/RELEASE.md](docs/RELEASE.md)。

## 開發

```bash
cd desktop
npm run tauri dev          # 開發模式（前端 HMR）
npm test                   # Vitest 與腳本測試
cd src-tauri
cargo test --lib           # Rust 單元測試（不需要麥克風或模型）
```

- 功能全覽：[docs/FEATURES.md](docs/FEATURES.md)
- 架構與原理：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- 產品規格與決策記錄：[docs/SPEC.md](docs/SPEC.md)。辨識服務順序與換手：[docs/STT_PROVIDER_CHAIN.md](docs/STT_PROVIDER_CHAIN.md)、[docs/STT_FAILOVER.md](docs/STT_FAILOVER.md)
- 發布流程：[docs/RELEASE.md](docs/RELEASE.md)。版本紀錄：[CHANGELOG.md](CHANGELOG.md)
- README 頂部的示範動圖與功能截圖：`python3 scripts/record-demo.py`。其餘截圖：`python3 scripts/capture-readme-media.py`。兩者都使用 QA 頁面的合成資料
- 貢獻方式：[CONTRIBUTING.md](CONTRIBUTING.md)。安全回報：[SECURITY.md](SECURITY.md)

`prototype/` 是最早的 Python 原型，已經凍結，只作為行為參考。錄音膠囊的 Swift 原始碼 `prototype/mic_indicator.swift` 仍放在這個資料夾，建置時會編入 App。日常開發都在 `desktop/` 進行。

## 致謝

ShuoType 使用了以下開源專案：

- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) 與 ggml：本機語音辨識引擎，用來執行 Whisper 模型。
- [Tauri](https://tauri.app/)：桌面應用程式框架。
- [OpenCC](https://github.com/BYVoid/OpenCC)（透過 ferrous-opencc）：將輸出轉換為台灣繁體用語。
- [Opus](https://opus-codec.org/)：上傳前的音訊壓縮。
- [handy-keys](https://github.com/handy-computer/handy-keys)：全域快捷鍵監聽。
- [Handy](https://github.com/cjpais/Handy)：Apple Intelligence 橋接的建置腳本改寫自 Handy 的 `build.rs`。
- [OpenTypeless](https://github.com/tover0314-w/opentypeless)：AI 整理的提示規則改寫自 OpenTypeless。

完整清單與各元件的授權全文見 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)，也可以在 App 的「設定 → 關於 → 開源授權」查看。

## 授權

本專案採用 [MIT License](LICENSE)。第三方元件與模型的授權見 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
