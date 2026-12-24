# STT 階段 3：主流雲端服務（Groq、Deepgram、OpenAI、Mistral）

狀態：已實作（2026-10-18）。
依據：`docs/STT_PROVIDER_CHAIN.md`（服務順序總設計）、`docs/STT_FAILOVER.md`（階段 2 換手，已合併）、
`docs/research/stt-openai-compatible-2026-10-18.md`（三家官方文件查證，下稱「查證」）。

## 1. 為什麼做、做到什麼程度

ShuoType 讓使用者自帶金鑰（BYOK），依自己排的順序使用多家雲端辨識，失敗時自動換下一家，最後退回本機。
實作前只有 ElevenLabs 與 Gemini；現已加入 Groq、Deepgram、OpenAI、Mistral。同類產品（VoiceInk、Spokenly、HyperWhisper）幾乎都支援 Groq 與 Deepgram，
其次是 OpenAI、ElevenLabs、Gemini、Mistral。

優先順序：**先做有免費額度的；付費的照目前大家常用的納入即可。**

- **Groq**：免費方案每天 28,800 秒音訊（約 8 小時）、每分鐘 20 次、每天 2,000 次（查證 G3 ✅；2026-12-06 重新查證：官方 Rate Limits 頁預設的 Free Plan 分頁仍是這組數字，Developer 方案在另一個分頁、高很多。12-04 那次把頁面上「以下是 Developer 方案」那句話誤讀成整張表都是付費方案，見 `docs/research/stt-provider-guide-2026-12-03.md`）。**本階段唯一做真金鑰實測的服務**。
- **OpenAI**：最主流的付費服務，沒有免費額度。
- **Mistral Voxtral**：付費服務。2026-10-18 實際登入確認：免費方案已**不能**使用 API 金鑰，要儲值或訂閱 Pro。

三家都提供 OpenAI 格式的 `POST {base}/audio/transcriptions`（multipart，回傳 `{"text": ...}`），所以共用一套傳輸程式。各家的欄位、錯誤格式、額度規則與資料條款則各自登記。

### 目標

1. 服務清單的「新增」選單出現 Groq、OpenAI、Mistral，行為跟 ElevenLabs、Gemini 完全一樣：金鑰存鑰匙圈、逐家同意、拖曳排序、模型選擇、資料揭露、連線測試、狀態顯示、失敗換手。
2. Groq 用真金鑰在 App 裡實際聽寫通過（正常、錯金鑰、斷網三種）。
3. 換手執行器（`failover.rs`）不認識任何服務的原則不變，新增三家不改它。新增一家仍要碰的地方（`ProviderId`、金鑰／同意的讀寫、`retry.rs` 與 pipeline 的辨識入口、lib.rs 的金鑰與連線測試指令、前端型別）都屬本階段工作；共用路徑應讓這些地方對三家只多一行或一個表項。

### 不做

- 自訂端點（使用者自填網址）：安全面要另外設計（任意主機會收到音訊），留到之後。
- AssemblyAI、Speechmatics、Soniox、Cloudflare：介面不是 OpenAI 格式，各要專屬串接，排在下一批。

（2026-10-18 改為以大眾常用的服務為主、一次到位：同類產品幾乎都支援的 **Deepgram** 併入本階段，見 §2.1。每一家都要有「服務確實可用」的證據，見 §4。）
- 串流辨識、說話者標記、時間戳記、長錄音切段。
- 準確度排名：沒有真人語料前，不在介面寫任何準確度宣稱（沿用既有原則）。

### 不可以發生（就算功能能動也算失敗）

- 金鑰出現在設定檔、歷史、log、錯誤訊息或前端狀態裡。
- 沒有逐家同意就送出音訊；同意一家就默默啟用另一家。
- 付費服務的「餘額不足」被當成暫時忙碌一直重試，或沒告訴使用者要去儲值。
- 把沒查證的事寫成肯定句（例如「Groq 不拿資料訓練」）。

## 2. 三家的差異（依查證，只寫有官方依據的）

| 項目 | Groq | OpenAI | Mistral |
|---|---|---|---|
| base URL | `https://api.groq.com/openai/v1` | `https://api.openai.com/v1` | `https://api.mistral.ai/v1` |
| 取得金鑰 | `https://console.groq.com/keys` | `https://platform.openai.com/api-keys` | `https://console.mistral.ai/`（側欄 API Keys） |
| 模型（第一個為推薦） | `whisper-large-v3`（準確度優先）、`whisper-large-v3-turbo`（較快、較便宜） | `gpt-transcribe`（官方推薦；`gpt-4o-mini-transcribe` 已公告 2027-02-26 下架，已移除） | `voxtral-mini-latest`（只有一個，不顯示模型選項） |
| 價格 | 免費方案內不收費；付費 $0.111／$0.04 每小時 | 約 $0.0045／$0.003 每分鐘 | $0.0035 每分鐘（Voxtral Mini Transcribe 3，2026-12-24 查） |
| 語言欄位 | 不送（2026-11-29 起；送 `zh` 時英文會被翻成中文） | `gpt-transcribe`：`languages[]=zh`、`languages[]=en`（**不可**同時送 `language`）；mini：`language=zh` | `language=zh` |
| 詞彙偏置 | `prompt`（≤224 tokens） | `gpt-transcribe`：`keywords[]`（每詞一行，不可含 `<`、`>`、換行）；mini：`prompt` | `context_bias`（≤100 個詞，非英文為實驗性） |
| 檔案上限 | 25 MB | 25 MB | 500 MB |
| 錯誤格式 | `{"error": {"message","type","code"}}` | 同左 | 根層 `{"message","type","code"}` |
| 額度用完 | 429；花費上限觸發時回 **400 `blocked_api_access`** | 429，`code` 為 `credit_balance_exhausted`、`*_spend_limit_exceeded`、`organization_usage_limit_exceeded`，或 `type`＝`insufficient_quota` | 402 |
| 忙碌 | 429（無上述 code）、500／502／503、498 | 429 `slow_down`、503 `server_is_overloaded`、500 | 429、500／502／503／504 |
| 每日額度何時重置 | **官方沒寫**（不可寫死時間） | 無免費額度 | 無免費額度 |
| 不送音訊的金鑰檢查（2026-11-11 起） | `POST /audio/transcriptions` 不附檔案 | 同左 | 同左 |
| 資料保留 | 預設不保留；除錯／濫用調查最多 30 天；可自行在 Data Controls 開零保留 | 此端點不保留（abuse monitoring 與 application state 皆為 None） | 官方未說明直接轉錄的保留期 |
| 拿去訓練 | 官方文件未說明 | 預設不使用，除非你主動同意 | 免費模式可能使用；可在 Admin → Privacy 關閉「Anonymous improvement data」 |

三家都未保證輸出繁體；ShuoType 現有的 `to_traditional` 會在辨識後統一轉繁，不需額外處理。

## 2.1 Deepgram（依 `docs/research/stt-deepgram-2026-10-18.md`）

| 項目 | 內容 |
|---|---|
| 端點／認證 | `POST https://api.deepgram.com/v1/listen`；`Authorization: Token <key>`（不是 Bearer） |
| 音訊 | 本文直接放完整音檔：2026-11-29 起 Ogg Opus 32 kbps（`Content-Type: audio/ogg`，見 `stt/upload.rs`），之前為 WAV；不送 `encoding`、`sample_rate`；上限 2 GB |
| 模型／語言 | `model=nova-3`、`language=multi`＋`language_hint=zh`、`language_hint=en`（2026-11-29 起；`zh-TW` 只有單語模式，英文整句會漏掉。多語模式輸出簡體，由 OpenCC 轉繁體） |
| 中英混說 | **官方明說指定單一語言時，其他語言的語音不會轉錄**；`multi` 不含中文。英文詞可能被漏掉，**必須實測**，介面先註明（2026-11-29 起：nova-3 多語模式已含中文，改送 `multi`＋`language_hint=zh,en`，29 個合成音檔錯字率 27.4% → 7.9%；加入服務時不再提醒漏字） |
| 格式 | `smart_format=true`（含標點）；`filler_words` 只對英文有效，不能當中文去贅詞 |
| 詞彙偏置 | 重複 `keyterm=` 參數；最多 100 項、合計 500 tokens，官方建議 20–50 項；**預錄每分鐘加收 $0.0013** |
| 回應 | `results.channels[0].alternatives[0].transcript`；中文是否字間帶空白官方沒寫，實測再決定 |
| 免費額度 | 註冊送 US$200，免信用卡，PAYG 區寫不過期；之後 Nova-3 多語每分鐘 $0.0052（單語 $0.0043） |
| 錯誤（根層 `err_code`／`err_msg`） | 401 `INVALID_AUTH`；401／403 `INSUFFICIENT_PERMISSIONS`；402 `ASR_PAYMENT_REQUIRED`；429 `TOO_MANY_REQUESTS`；400 `Bad Request`；422 `ASR_UNPROCESSABLE_ENTITY`；5xx |
| 資料 | **預設參加模型改進計畫（MIP），音訊與逐字稿會被保留用於訓練**；每次請求帶 `mip_opt_out=true` 可退出，退出後只保留到處理完成。官方提醒退出可能影響價格但沒寫數字 |
| 金鑰檢查（2026-11-11 起） | `POST https://api.deepgram.com/v1/listen?model=…&language=multi`，空本文 |
| 金鑰頁 | `https://console.deepgram.com/` → 選專案 → Settings → API Keys |

設計決定：
- 一律送 `mip_opt_out=true`。隱私優先；若實測發現額度扣得明顯較快，再重新評估。
- 字典詞彙最多送 50 個，取官方建議區間的上緣；開關說明寫明 Deepgram 會加收費用。
- 中文字間空白先不處理，Task 7 實測後再決定。

## 3. 已決定的做法

### 3.1 共用傳輸，逐家設定

- 新增 `stt/openai_compat.rs`：只負責「組 multipart（記憶體內音檔：Groq 自 2026-11-29 起 Ogg Opus 32 kbps、OpenAI／Mistral 仍為 16 kHz mono 16-bit WAV，見 `stt/upload.rs`）→ 帶 Bearer 送出 → 解析 `text`」，以及計時、取消、逾時與「是否已送出」的處理，行為與 `gemini::transcribe_timed` 一致。
- 每家以一份設定描述差異：base URL、鑰匙圈名稱、檔案上限、依模型決定要送哪些欄位（語言、偏置）、錯誤分類函式。分類函式放各家自己的模組或區塊，**不寫成一個大 match**。
- Groq 的 400 只有 `code` 為 `blocked_api_access` 時才算額度用完。
- 檔案上限依各家設定，同時不得超過共用送出程式本身的上限。
- `gpt-transcribe` 送 `languages[]=zh` 與 `languages[]=en`。這是官方文件的多語用法，但中文尚未實測。
- 只送該家文件明列的欄位。不送 `response_format`、`temperature`（Mistral 沒列、OpenAI 新模型的支援矩陣不完整；預設值本來就是 JSON）。
- 錄音超過該家檔案上限：不送出，回 `Rejected`（`sent:false`），由換手執行器換下一家。

### 3.2 服務表登記（`stt/provider.rs`）

- `ProviderId` 新增 `Groq`、`OpenAI`、`Mistral`，代號 `groq`、`openai`、`mistral`（寫進設定與歷史，之後不可改名）。
- 能力：三家都沒有原生去贅詞；都需要金鑰與同意。
- 等待上限：沿用 `10 秒＋0.75×錄音秒數`，hard_cap Groq 60 秒、OpenAI 90 秒、Mistral 90 秒。
- 額度恢復：三家都用 `ProbeAfter(1 小時)`（Groq 官方沒寫重置時間；付費的儲值後要能自己恢復）。
- `retry-after`（設計決定）：分類器在 `retry-after` 大於 60 秒時把 429 升級為 `QuotaExhausted`。`health.rs` 做一個小改動：`QuotaExhausted` 帶有 `retry_after` 時，恢復時間取 `now + retry_after`，沒有才用服務表的 `QuotaReset`。`RateLimited` 的 60 秒暫停規則不變。
- 模型的免費額度欄：Groq 兩個模型都寫「每天約 8 小時音訊」，出處「Groq 官方 Rate Limits（2026-10）」，不標提醒色（2026-12-04 曾誤改為「有免費方案，額度在 Groq Console 查看」；2026-12-06 起改為「每分鐘 20 次、每天 2,000 次，每天最多 8 小時音訊」，出處「Groq 官方 Rate Limits 頁 Free Plan 表格（2026-12-06）」）。OpenAI、Mistral 不填。

### 3.3 錯誤分類

照第 2 節的表格，先比對官方明列的 `code`／`type`，比對不到再用共用的 `fallback_kind(status)`。重點：

- OpenAI 的帳務類 429 → `QuotaExhausted`；其他 429 → `RateLimited`。
- Groq 400 `blocked_api_access` → `QuotaExhausted`；其他 400 → `Rejected`。
- Mistral 402 → `QuotaExhausted`。
- 模型無法使用（`code` 以 `model_` 開頭，例如 `model_not_found`、`model_decommissioned`；Mistral `invalid_model`／1500；端點固定時的 404）→ `Permission`（需要處理，換模型或連線測試成功才再試；2026-12-06 起，原本是 `Rejected`）。設定頁只在服務有一個以上模型時顯示模型選單，所以只有一個模型的服務（OpenAI、Mistral，以及 Deepgram 的模型／語言組合錯誤）說明不叫人換模型，改請使用者到該服務後台確認後再按測試連線。
- **帳務類**的額度用完（OpenAI 帳務 429、Groq `blocked_api_access`、Mistral 402）是整個帳號的問題，暫停整家服務（與 Auth 相同用 `(id, "*")`），不只暫停該模型（設計決定）。Groq 的每日音訊額度官方是逐模型列出，仍只暫停該模型。
- Groq 的「每日額度用完」沒有可靠的固定字串：靠既有規則（10 分鐘內第 3 次 `RateLimited` 升級為額度用完），或 `retry-after` 大於 60 秒時直接判額度用完。
- 連線階段逾時 → `Unreachable`（`sent:false`），與 ElevenLabs／Gemini 相同。
- 錯誤訊息（膠囊與狀態列顯示）依類型與服務寫：例如「Groq 今日免費額度已用完」「OpenAI 餘額不足，請到 OpenAI 儲值」「Mistral 需要先儲值才能使用 API」「金鑰無效」「權限不足」。只存 `code`，不存完整回應。

### 3.4 設定、同意與鑰匙圈

- 同意鍵：`groq_stt_consent`、`openai_stt_consent`、`mistral_stt_consent`；鑰匙圈服務名：`Claro ASR Groq`、`Claro ASR OpenAI`、`Claro ASR Mistral`。沿用 Gemini 的讀寫方式（含記憶體快取）。2026-11-05 起所有金鑰改存 `secrets.rs` 的單一鑰匙圈項目（slot `stt:<服務 id>`），上述舊項目只在第一次讀取時搬入（見 ARCHITECTURE §9）。
- 連線測試：2026-11-11 起改由 `stt/check.rs` 對辨識端點送不附音訊的請求（原本 `GET /models` 會被只開辨識權限的受限金鑰擋下而誤判），不送音訊、不吃辨識額度。
- `stt_failover_ack`、`effective_route`、暫停與恢復、手動重試：全部沿用，不改規則。

### 3.5 字典詞彙

- 三家都可以送字典詞彙（Groq `prompt`、OpenAI `keywords[]`／`prompt`、Mistral `context_bias`）。字典詞彙也是會外送的資料，所以比照 ElevenLabs：**每家一個「使用字典詞彙」開關，預設關**，開了才送。
- 設定鍵（設計決定）：新增 `stt_keyterms`（物件，依服務代號存布林，例如 `{"groq": true}`）；ElevenLabs 維持既有 `elevenlabs_keyterms`，不遷移。
- 送哪些詞（設計決定）：只送**個人詞彙**（詞彙表＋字典的正確寫法，經 ElevenLabs 同一套清理，最多 100 個），**不送畫面上下文詞彙**——畫面詞彙的分享同意目前只屬於 ElevenLabs。資料收據每筆記該服務實際送出的詞數。
- 送法：
  - Groq 與 OpenAI mini 送 `prompt`，必須在 224 個 Whisper token 內。實作者先確認 `build_initial_prompt` 的預算；若不同，另寫保守截斷（寧可少送）。
  - `gpt-transcribe` 送 `keywords[]`，最多 100 個詞（設計決定；官方沒寫上限），並過濾掉含 `<`、`>`、換行的詞。被拒絕時不自動去掉詞彙重送，照一般 `Rejected` 換下一家。
  - Mistral 送 `context_bias`，最多 100 個詞。
- `VocabBias` 可新增變體表達這三種送法；`InitialPrompt` 繼續只代表本機 Whisper。

### 3.6 介面（`SttServices.tsx` 等）

- 新增選單：Groq 標「免費額度」；OpenAI、Mistral 不加標籤。
- 第 2 層（金鑰、計費說明、模型、允許傳送音訊）與第 3 層（資料如何處理、模型比較、進階）沿用既有三層結構，文案：
  - Groq 計費：「免費方案 · 每天約 8 小時音訊；未綁付款方式不會收費」（2026-12-04 曾誤改為「免費方案 · 額度在 Groq Console 查看；未綁付款方式不會收費」；2026-12-06 起改為「免費方案 · 每天最多 8 小時音訊、2,000 次；未綁付款方式不會收費」）
  - OpenAI 計費：「依用量計費 · 約每分鐘 US$0.0045」
  - Mistral 計費：「依用量計費 · 每分鐘 US$0.0035；需先在 Mistral 儲值」
  - 同意第一句：「音訊將傳送至 ○○ 辨識。」Mistral 加提醒句：「預設可能用於改進 Mistral 模型，可在 Mistral 後台關閉。」
  - 資料揭露兩列（資料保留、模型訓練）照第 2 節表格，官方沒寫的顯示「官方文件未說明」並用淡色。
- `retryDisclosure.ts`、`DataRouteSummary.tsx` 目前把 Gemini／ElevenLabs 的名稱與網域寫死，改成從後端的服務資料取，新增服務時不用再改這兩個檔。若現有指令沒有提供名稱與網域，就在既有的服務清單回應裡加欄位，不另開新指令。`types.ts` 的 `stt_provider` 型別一併放寬。其他寫死服務代號的前端檔案與測試（`Settings.tsx` 等）由實作者盤點後一併處理。
- QA 頁：新增或擴充 scenario，能看到三家的展開區與暫停狀態。

## 4. 驗收

- 單元測試：每家的錯誤分類（第 2 節每一列至少一個案例）、請求欄位（每個模型送哪些欄位、不送哪些）、檔案超過上限不送出、詞彙開關關閉時不送詞彙。用本地 mock 伺服器驗證 multipart 內容與標頭，不連真服務。
- 既有測試全過、clippy 無警告、lint／TypeScript 通過。
- **Groq 實機**：把金鑰貼進 ShuoType 設定頁，用 `npm run tauri build` 產物驗證：
  1. 正常聽寫，歷史紀錄的 `stt_provider`／`stt_model`／資料收據正確。
  2. 故意填錯金鑰 → 顯示「需要處理」並換下一家。
  3. 拔網路 → 直接退本機。
  驗證時不出聲、不合成全域鍵盤事件（沿用專案驗證鐵律）；音訊用 `say -o` 產生後走 `transcribe_file` 或等效路徑。
- OpenAI、Mistral 只用 mock 驗證，介面上不宣稱已實測；文件記錄「尚未以真金鑰驗證」。

## 5. 交給實作者決定

- 三家設定用 struct 表、trait，還是各自的小模組；只要符合「新增一家＝登記＋分類＋入口一行」。
- mock 伺服器的寫法（專案裡若已有就沿用）。
- 錯誤訊息的實際措辭，在第 3.3 節的語氣範圍內。

## 6. 實作後的變更與實測（2026-10-18）

### 6.1 同意改併入「新增服務」

展開區的「允許傳送音訊」開關多餘：新增服務、貼金鑰、啟用，在使用者行為上已經是同一個決定。改為：在「新增服務」選單選某家後，同一個選單切換成確認步驟（「加入 ○○」、該服務的傳送說明與提醒、「傳送至 host」、取消／加入），按「加入」即視為同意。六家雲端服務一起改。已同意的服務展開區不再有開關，「資料如何處理」移到金鑰說明下方；舊資料中尚未同意的服務仍顯示原本的開關。仍是逐家、明確的同意；後端送出前的同意檢查不變。

### 6.2 真金鑰實測

方法：`cargo run --release --example cloud_stt -- <服務> --check` 與 `-- <服務> <wav> [模型]`，金鑰從鑰匙圈讀（在 ShuoType 設定頁存入），不印出。測試音以 `say -v Meijia -o` 合成（不播放）後轉 16 kHz mono WAV。**合成語音只能證明服務可用，不能當準確度排名。**

| 服務／模型 | 測試音 | 耗時 | 結果（ShuoType 後處理後） |
|---|---|---|---|
| Groq whisper-large-v3 | 中文 5.5 秒 | 3.9 秒 | 今天天氣很好，我們下午三點在會議室討論新的設計稿。（全對） |
| Groq whisper-large-v3-turbo | 中文 | 5.3 秒 | 同上 |
| Deepgram nova-3 | 中文 | 7.9 秒 | 今天天氣很好我們下午3點在會議室討論新的設計稿（無標點） |
| Groq whisper-large-v3 | 中英混說 9.4 秒 | 8.0 秒 | 我今天用Python寫了一個API,然後部署到Github上面，明天再跟ShuoType的團隊開會。 |
| Groq whisper-large-v3-turbo | 中英混說 | 2.2 秒 | 同上（GitHub 大小寫正確） |
| Deepgram nova-3 | 中英混說 | 4.9 秒 | 我今天用pyth寫了一個api然後部署到github上面明天再跟shuotypew的團隊開會 |

結論：
- 兩家連線測試與辨識都可用。Groq 中文與中英混說都正確（原輸出簡體，由 `to_traditional` 轉繁）。
- Deepgram 證實 §2.1 的風險：英文詞被截斷或拼錯、全部小寫、`smart_format=true` 仍沒有標點；中文字間沒有多餘空白（不需去空白）。建議排在 Groq 之後當備援。
- 既有問題（非本階段引入）：英文詞後的半形逗號沒有轉全形（「API,然後」）。
- 尚未以真金鑰驗證：OpenAI、Mistral（需付費）；App 內完整聽寫與換手（需真人按熱鍵）。
