<div align="center">

<img src="docs/images/icon.png" width="128" alt="ShuoType 圖示">

# ShuoType

**中文照常說，英文術語保留。**

按住快捷鍵說話，放開，文字就貼在游標的位置。<br>
macOS 的開源語音輸入，辨識可以全在本機，也可以用你自己申請的雲端金鑰。

**繁體中文** · [English](README.en.md) · [更新紀錄](CHANGELOG.md) · [隱私與資料去向](#隱私與資料去向)

[![下載 macOS 版](https://img.shields.io/badge/%E4%B8%8B%E8%BC%89-macOS%20%C2%B7%20Apple%20Silicon-4966e9?style=for-the-badge&logo=apple&logoColor=white)](https://github.com/livejiaquan/ShuoType/releases/latest)

[![最新版本](https://img.shields.io/github/v/release/livejiaquan/ShuoType?include_prereleases&style=flat-square&label=%E7%89%88%E6%9C%AC)](https://github.com/livejiaquan/ShuoType/releases)
[![macOS 11+](https://img.shields.io/badge/macOS-11%2B-555?style=flat-square)](#安裝與第一次打開)
[![MIT License](https://img.shields.io/badge/license-MIT-555?style=flat-square)](LICENSE)
[![沒有使用分析](https://img.shields.io/badge/%E4%BD%BF%E7%94%A8%E5%88%86%E6%9E%90-%E6%B2%92%E6%9C%89-555?style=flat-square)](#隱私與資料去向)

<br>

<img src="docs/images/demo.webp" width="900" alt="ShuoType 示範：在設定裡排辨識服務的順序、打開「加入雲端服務」看 Deepgram 的免費額度與資料用途，再到歷史紀錄展開一筆，看資料收據寫著音訊送到 api.groq.com">

<sub>示範畫面：真的介面，資料是合成的。</sub>

</div>

> [!NOTE]
> **裝之前先知道**：這是第一個公開預覽版。下載版只支援 Apple Silicon，**沒有經過 Apple 公證**，第一次打開要到系統設定多按一次「仍要打開」（[步驟](#安裝與第一次打開)）。介面目前只有繁體中文，辨識與輸出固定為台灣華語。

<details>
<summary><kbd>目錄</kbd></summary>

- [怎麼用](#怎麼用)
- [為什麼用 ShuoType](#為什麼用-shuotype)
- [功能](#功能)
- [安裝與第一次打開](#安裝與第一次打開)
- [第一次使用](#第一次使用)
- [隱私與資料去向](#隱私與資料去向)
- [已知限制](#已知限制)
- [常見問題](#常見問題)
- [回報問題](#回報問題)
- [類似的專案](#類似的專案)
- [從原始碼建置](#從原始碼建置)
- [致謝](#致謝)

</details>

## 怎麼用

1. **按住** `fn`（🌐），螢幕下方出現錄音膠囊。
2. **說話**，中文和英文術語照平常夾著說。
3. **放開**，文字貼在游標的位置。

游標在哪個 App，文字就貼到哪裡。長段落、取消、翻譯和改寫的按法見[第一次使用](#第一次使用)。

## 為什麼用 ShuoType

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/feature-services.webp" alt="設定裡的辨識服務清單：Groq、Google Gemini、本機 Whisper 由上往下依序使用">
      <h3>辨識服務你來排</h3>
      本機 Whisper 一直在最後當備援。加入 Groq、Deepgram、Gemini 等雲端服務後照你排的順序用，某一家額度用完、忙碌或金鑰出問題，下一句自動換下一家。
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/feature-guide.webp" alt="「加入雲端服務」面板：展開 Deepgram，列出免費額度、要不要信用卡、資料用途與中文支援">
      <h3>加入之前先看清楚</h3>
      每家的免費額度、要不要綁信用卡、音訊會不會被拿去訓練，都整理在加入面板裡，附官方頁面連結。按「加入」並確認之後，這一家才會收到你的音訊。
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/images/feature-receipt.webp" alt="歷史紀錄展開一筆：原文、整理後的文字，以及資料收據寫著音訊送到 api.groq.com、文字送到 Gemini">
      <h3>每一筆都有資料收據</h3>
      送了什麼、送到哪個網域、花了多久，歷史紀錄裡都查得到。開了 AI 整理，也看得到原本說的話；不滿意按 <code>⌃⌘Z</code> 換回原文。
    </td>
    <td width="50%" valign="top">
      <img src="docs/images/feature-dictionary.webp" alt="字典頁：新增詞 Kubernetes，下面是 FedAvg、non-IID 等已加入的詞">
      <h3>專有名詞教一次就好</h3>
      把 FedAvg、non-IID、Kubernetes 這類詞加進字典，辨識就會認得；常被聽錯的可以設定固定替換（派火炬 → PyTorch）。
    </td>
  </tr>
</table>

## 功能

- **按住說話、放開貼上**：預設鍵 `fn`（🌐）。快點一下進入免持模式，說完再按一次；錄音中按 Esc 直接丟掉。
- **辨識服務你來排**：本機 Whisper 永遠是最後的備援；可以加入 ElevenLabs、Google Gemini、Groq、Deepgram、OpenAI、Mistral，照你排的順序用。某一家額度用完、忙碌或金鑰出問題，自動換下一家。
- **AI 整理（選用，預設關閉）**：刪贅詞、改口只留最後的說法、口述的「第一、第二」排成清單。多出原文沒有的數字或少了否定詞，就不採用整理結果、改貼原文。
- **翻譯與改寫（選用）**：`⌃⌥T` 說中文、貼出英文（目標語言可以換成日文、韓文等，共八種）；先選取一段文字，按 `⌃⌥Space` 用說的告訴它怎麼改。
- **字典**：加入 FedAvg、non-IID 這類詞讓辨識認得，或設定固定替換（派火炬 → PyTorch），可以從 CSV／TXT 匯入。
- **不會掉字**：游標換了位置、貼不上時，膠囊會留一張「複製最後的轉錄」卡片；`⌃⌘V` 貼上上一筆，`⌃⌘Z` 把 AI 整理的結果換回原文。

ShuoType 免費、開源（MIT）；雲端服務由各家依你的方案計費。

## 安裝與第一次打開

**需求**：Apple Silicon（M 系列晶片）、macOS 11 以上（目前只在 macOS 26 實機測過）。Intel Mac 沒有下載版，請[從原始碼建置](#從原始碼建置)。

要在本機辨識，還需要在首次設定裡下載語音模型（不會自動下載）：最小約 0.5 GB，最準的 Large v3 約 3.1 GB；記憶體 12 GB 以下的 Mac 會推薦約 1.1 GB 的量化版。只用雲端辨識就不用下載。

1. 到 [Releases](https://github.com/livejiaquan/ShuoType/releases) 下載 `.dmg` 和同名的 `.sha256`。
2. （建議）在「終端機」確認檔案沒有損壞或被換掉，看到 `OK` 再繼續：
   ```bash
   cd ~/Downloads && shasum -a 256 -c ShuoType_<版本>_aarch64.dmg.sha256
   ```
3. 打開 dmg，把 ShuoType 拖進「應用程式」。
4. **第一次打開會被 macOS 擋下**，因為這個 App 只有 ad-hoc 簽章、沒有付費的 Apple 公證：
   - 雙擊 ShuoType，看到「無法打開」時按「完成」。
   - 打開「系統設定 → 隱私權與安全性」，捲到最下面，在 ShuoType 那一行按 **「仍要打開」**，輸入登入密碼後再按一次「打開」。只要做一次。
   - 也可以在終端機執行 `xattr -dr com.apple.quarantine /Applications/ShuoType.app`，之後就能直接打開。這行只移除「從網路下載」的標記；請只對確認過 SHA256 的檔案這樣做。

**會要兩個權限，各用在這裡**：

- **麥克風**：錄你說的話。
- **輔助使用**：接收快捷鍵、把文字貼到游標處、確認游標所在的欄位。另外有兩個預設開啟、只在這台 Mac 上運作的功能也用到它：「畫面詞彙」（聽寫時讀前景視窗的文字，挑出專有名詞幫辨識；只在記憶體，不送到雲端）和「打字時提醒用語音」（只計打了幾個鍵，不記按了什麼）。兩個都可以在設定裡關掉。

不需要螢幕錄影、相機或完整磁碟取用權；密碼欄位永遠不讀。

## 第一次使用

打開後會直接進入首次設定，一共五步：

1. **選擇服務**：加入雲端辨識服務（面板裡列了各家的免費額度、要不要信用卡、資料會不會拿去訓練，「取得金鑰」直接連到官方頁），或下載本機模型（先顯示大小，按了才下載）。
2. **允許貼上**：授予「輔助使用」。授權後快捷鍵自動啟用。清單裡已經勾了卻還是不能用，展開「已勾選，還是不能用？」照著做。
3. **確認收音**：看麥克風音量條有沒有動（不辨識、不保存、不傳送）。
4. **試說一句**：點 App 裡的練習框，按住快捷鍵說一句話，文字出現就完成。按了沒反應可以在這一步換快捷鍵。
5. **AI 整理（選用）**：開啟 Gemini 整理，或直接完成。

**用 `fn` 之前**：到「系統設定 → 鍵盤」，把「按下 🌐 鍵時」改成「不執行任何動作」，不然會跳出表情符號或系統聽寫。外接鍵盤常常沒有 fn，或 fn 的訊號不會傳給 macOS，這時換成別的組合鍵即可（例如 `⌥⇧C`）。

**日常用法**

| 想做的事 | 怎麼做 |
|---|---|
| 聽寫 | 按住 `fn` 說話，放開出字 |
| 長段落不想一直按著 | 快點一下 `fn` 進入免持，說完再按一次（或點膠囊的 ✓） |
| 不要這段了 | 錄音中按 Esc，直接丟掉 |
| 說中文、貼英文 | 按住 `⌃⌥T` 說話 |
| 改寫一段文字 | 先選取，按住 `⌃⌥Space` 說怎麼改（例如「改成正式一點」） |
| 剛剛那段沒貼上 | `⌃⌘V` 貼上上一筆，或從選單列的「最近聽寫」複製 |
| AI 整理改得不對 | `⌃⌘Z` 換回原文 |

快捷鍵都可以在「設定 → 一般」更改或停用。單次錄音最長 9 分鐘，最後一分鐘膠囊會倒數。

## 隱私與資料去向

**預設**：本機辨識、AI 整理關閉、不連網（除了下面的更新檢查）。你加入某個雲端服務、並在「加入」那一步確認之後，那一家才會收到資料。換手只會換到你加入過的服務。

**雲端辨識送出什麼**：放開快捷鍵後，記憶體裡的錄音直接送到你選的服務，不經過任何 ShuoType 的伺服器（我們沒有伺服器，也不收集使用資料）。ElevenLabs、Deepgram、Groq 會先在本機壓縮成 Ogg Opus 再上傳。如果你在該服務開了「字典詞彙」，會一起送出你字典裡的詞；不送畫面文字、App 名稱或視窗標題。

**錄音時先連線**：為了放開後快一點，ShuoType 會在你開始錄音（部分服務是放開快捷鍵）時，先跟這次會用到的辨識服務與 AI 整理服務建立加密連線。這一步不帶金鑰、錄音或文字，只連到你已經加入的服務；所以即使你按 Esc 取消，該服務也看得到一次來自你 IP 的連線。本機辨識且沒開 AI 整理時不會有這個連線。

| 服務 | 網域 | 備註 |
|---|---|---|
| ElevenLabs Scribe v2 | `api.elevenlabs.io` | 詞彙提示另外計費 |
| Google Gemini | `generativelanguage.googleapis.com` | 免費方案的內容可能被拿去改進 Google 產品；辨識與 AI 整理共用同一把金鑰 |
| Groq Whisper | `api.groq.com` | 免費方案每天最多 8 小時音訊、2,000 次 |
| Deepgram Nova-3 | `api.deepgram.com` | 每次請求都帶 `mip_opt_out=true`，不參加模型改進計畫 |
| OpenAI | `api.openai.com` | 還沒用真實金鑰測過 |
| Mistral Voxtral | `api.mistral.ai` | 還沒用真實金鑰測過；要先儲值才能用 API |

各家的留存與訓練政策以你的帳戶設定為準，加入服務時介面會列出官方說明與連結。

**AI 整理、翻譯、改寫**：和辨識分開同意。AI 整理送出辨識文字和前景 App 的類別（例如「聊天」「郵件」），不送畫面文字；改寫會送出你選取的文字（最多 5,000 字）。密碼管理器這類敏感 App 整個跳過。

**這台 Mac 上存了什麼**

- 歷史文字：`~/.shuotype/history.jsonl`，預設永久保存；可以改成 30 天、7 天、24 小時或不保留，也可以隨時清除或一筆一筆刪。
- 錄音：開著歷史時，每段聽寫的音訊存在 `~/.shuotype/recordings/`，最多 7 天、總共最多 200 MiB，用來在辨識失敗時重新辨識。Esc 取消的錄音不存。
- 畫面詞彙讀到的內容只在記憶體，不寫入磁碟。設定、歷史、錄音的檔案權限是 0600，資料夾 0700。
- API 金鑰存在 macOS 鑰匙圈，不寫進任何設定檔。
- 本機診斷記錄只記狀態、耗時與錯誤類別，不記聽寫內容、音訊或金鑰，不會自動上傳。

**更新檢查**：每天最多一次向 `api.github.com` 查最新的正式版號，只送出版本字串；可以在「設定 → 關於」關閉。有新版只在首頁提示，不會自動下載。

## 已知限制

- 介面與文件只有繁體中文；辨識與輸出固定為台灣華語、繁體中文。
- 只有 Apple Silicon 下載版；Intel Mac 要自己建置，而且沒有定期測試。
- 沒有 Apple 公證：**每次更新後 macOS 都會當成新的 App**，要再放行一次、重新勾選「輔助使用」，鑰匙圈也會再問一次登入密碼（輸入後按「永遠允許」）。
- 沒有自動更新，有新版時要自己下載 dmg 覆蓋。
- 只在 macOS 26 實機測過；macOS 11–15 還沒有實機驗證。
- `fn` 鍵在非 Apple 鍵盤上常常收不到，見[第一次使用](#第一次使用)。
- OpenAI、Mistral 辨識只有自動化測試；Deepgram 的標點比較少；翻譯與改寫還沒在多台機器上驗收。
- 外觀只有深色。

## 常見問題

**為什麼 macOS 說「無法驗證開發者」？**
因為沒有 Apple 公證（需要每年付費的開發者帳號）。程式碼全部公開，下載檔由 GitHub Actions 從公開原始碼建置並附 SHA256；不想信任預編檔，可以[自己建置](#從原始碼建置)。

**要花錢嗎？**
ShuoType 免費，本機辨識也免費。雲端服務照各家方案計費，例如 Groq 免費方案每天最多 8 小時音訊、Deepgram 註冊送 US$200、Google Gemini 免費層有每日次數上限，以各家官網為準。

**和 Typeless、Wispr Flow 有什麼不同？**
用法一樣是按住說話、放開貼上。差別在 ShuoType 開源、可以完全在本機辨識、雲端用你自己的金鑰且逐家同意，而且針對華語與中英混說調整。缺點是設定步驟比較多、沒有 Apple 公證、目前只有 macOS 與繁中介面。想要跨平台、純本機的開源工具，可以看看 [Handy](https://github.com/cjpais/Handy)。

## 回報問題

- **問題與建議**：到 [Issues](https://github.com/livejiaquan/ShuoType/issues) 開一則。App 側欄的「?」→「回報問題…」可以複製版本、系統與診斷記錄，直接貼上；內容不含聽寫文字、錄音和金鑰。
- **安全性問題**：不要開公開的 issue，請照 [SECURITY.md](SECURITY.md) 私下回報。
- **想貢獻程式碼**：先看 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 類似的專案

- [Handy](https://github.com/cjpais/Handy)：開源，Windows、macOS、Linux 都能用，完全在本機辨識。
- [VoiceInk](https://github.com/Beingpax/VoiceInk)：macOS，在本機辨識；原始碼公開，官網另外販售授權。
- [OpenWhispr](https://github.com/OpenWhispr/openwhispr)：開源、跨平台，本機或自帶金鑰的雲端辨識。
- [Hex](https://github.com/anomalyco/hex)：開源，Mac、Windows、Linux，在本機辨識。
- Typeless、Wispr Flow：商用服務，辨識在雲端。

ShuoType 的不同在於：為華語和中英混說調整（輸出台灣繁體、英文術語不轉中文），可以把好幾家雲端服務排成順序、失敗自動換手，每一筆聽寫都留資料收據。

## 從原始碼建置

需求：macOS 11+、Rust stable、Node 20.19+（或 22.12+）、Xcode Command Line Tools、`brew install cmake`。`npm run build` 會先檢查工具，缺什麼一次列出來。

```bash
git clone https://github.com/livejiaquan/ShuoType && cd ShuoType/desktop
npm install
npm run tauri build
# 產物：src-tauri/target/release/bundle/macos/ShuoType.app（拖進「應用程式」）
```

第一次編譯會連語音辨識引擎一起編，要一段時間，建置資料夾會佔用數 GB。自己建置的 App 用本機的臨時簽章，重新建置後 macOS 可能要你重新授權「輔助使用」；想固定簽章身分見 [docs/RELEASE.md](docs/RELEASE.md)。

## 開發

```bash
cd desktop
npm run tauri dev          # 開發模式（前端 HMR）
npm test                   # Vitest ＋ 腳本測試
cd src-tauri
cargo test --lib           # Rust 單元測試（不需要麥克風或模型）
```

- 功能全覽：[docs/FEATURES.md](docs/FEATURES.md)
- 架構與原理：[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
- 產品規格與決策記錄：[docs/SPEC.md](docs/SPEC.md)；辨識服務順序與換手：[docs/STT_PROVIDER_CHAIN.md](docs/STT_PROVIDER_CHAIN.md)、[docs/STT_FAILOVER.md](docs/STT_FAILOVER.md)
- 發布流程：[docs/RELEASE.md](docs/RELEASE.md)；版本紀錄：[CHANGELOG.md](CHANGELOG.md)
- README 頂部動圖與功能小卡：`python3 scripts/record-demo.py`；其他截圖：`python3 scripts/capture-readme-media.py`（都用 QA 頁的合成資料）
- 貢獻方式：[CONTRIBUTING.md](CONTRIBUTING.md)；安全回報：[SECURITY.md](SECURITY.md)

`prototype/` 是最早的 Python 原型（已凍結，作為行為參考）；錄音膠囊的 Swift 原始碼 `prototype/mic_indicator.swift` 仍放在這裡，建置時會編進 App。日常開發都在 `desktop/`。

## 致謝

ShuoType 用了這些開源專案：

- [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) 與 ggml：本機語音辨識引擎，執行 Whisper 模型。
- [Tauri](https://tauri.app/)：桌面應用程式框架。
- [OpenCC](https://github.com/BYVoid/OpenCC)（經 ferrous-opencc）：把輸出轉成台灣繁體用語。
- [Opus](https://opus-codec.org/)：錄音上傳前的壓縮。
- [handy-keys](https://github.com/handy-computer/handy-keys)：全域快捷鍵監聽。
- [Handy](https://github.com/cjpais/Handy)：Apple Intelligence 橋接的建置腳本改寫自它的 `build.rs`。
- [OpenTypeless](https://github.com/tover0314-w/opentypeless)：AI 整理的提示規則改寫自它。

完整清單與各自的授權全文在 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)，App 的「設定 → 關於 → 開源授權」也看得到。

## License

MIT。第三方元件與模型授權見 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
