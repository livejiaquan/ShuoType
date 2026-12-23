# Groq、Mistral Voxtral、OpenAI 轉錄 API 官方文件查證

查證日：2026-10-18（Asia/Taipei）。範圍：完成錄音後的檔案轉錄；Realtime 只用於辨別不同端點，不能視為 multipart 檔案轉錄模型。

## 讀法與證據邊界

- ✅：本次實際開啟的官方頁面明載；代表文件陳述，不代表實際 API、帳號資格或中文品質已驗收。
- ⚠️：只有第三方證據。本報告不採第三方來源，因此沒有以此標記填入結論。
- ❓：已讀官方頁面未找到、抓取失敗，或官方資料互有衝突而不能確定。不是斷言功能不存在。
- 每列的來源編號均連至實際讀取的官方 URL；文末列出完整 URL。未登入、未註冊、未建立金鑰、未傳送音訊、未呼叫付費推論。
- 價格均為美元。分鐘／小時換算明標「換算」；估計單價不等於固定計費單價。MB 沿用官方寫法，不自行當成 MiB。
- 「支援 WAV」不能單獨證明所有 WAV codec、位元深度都支援；本報告將 16 kHz／mono／16-bit 的完整組合獨立判定。

## 1. Groq speech-to-text

### Q1：端點、認證、欄位與檔案

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 完整端點 | ✅ `POST https://api.groq.com/openai/v1/audio/transcriptions` | [G2][G2] |
| 認證與內容型別 | ✅ `Authorization: Bearer <GROQ_API_KEY>`；檔案範例為 `multipart/form-data` | [G2][G2] |
| 必填欄位 | ✅ `model`；音訊使用 `file` 或 `url`，至少提供一種。`file` 是檔案內容，不只是路徑字串 | [G2][G2] |
| 語言與偏置 | ✅ 選填 `language`（ISO-639-1）、`prompt`。❓ 未找到 `context_bias` 欄位 | [G2][G2] |
| 格式、溫度 | ✅ `response_format`：`json`（預設）、`text`、`verbose_json`；`temperature`：0–1，預設 0 | [G2][G2] |
| 接受格式 | ✅ `flac, mp3, mp4, mpeg, mpga, m4a, ogg, wav, webm` | [G1][G1] |
| 最大檔案 | ✅ 文件同時寫 Free 25 MB、Developer 100 MB，以及直接 attachment 最大 25 MB、較大檔案改用 `url`。❓ 不把 Developer 100 MB 解讀成已確認可直接 multipart 上傳 100 MB | [G1][G1] |
| 其他長度限制 | ✅ 最短 0.01 秒；每請求至少計費 10 秒 | [G1][G1] |
| 16 kHz mono 16-bit WAV | ✅ WAV、預處理至 16 kHz mono 有明載，並建議 WAV 降低延遲。❓ 頁面未明載 16-bit PCM 的完整接受保證；本次沒有音訊實測 | [G1][G1] |

### Q2：目前模型、準確／速度選擇與價格

| 模型 ID | 官方定位 | USD／小時 | USD／分鐘 | 來源 |
|---|---|---:|---:|---|
| ✅ `whisper-large-v3` | ✅ 錯誤敏感、多語言情境；準確度優先 | ✅ 0.111 | ✅ 0.00185（換算） | [G1][G1]、[G5][G5] |
| ✅ `whisper-large-v3-turbo` | ✅ 速度／性價比優先；多語言轉錄 | ✅ 0.04 | ✅ 約 0.000666667（換算） | [G1][G1]、[G6][G6] |

✅ 這兩個是當前 API reference 明列的轉錄模型。❓ 未登入列舉實際帳號可用模型，不能保證每個帳號的即時權限。[G2][G2]

### Q3–Q5：中文、詞彙提示與免費層

| 題目／細項 | 查證結果 | 官方來源 |
|---|---|---|
| Q3 中文／Mandarin | ✅ 兩模型標為 multilingual。❓ 已讀 Groq 指南及模型頁未列 Mandarin／中文的逐語言清單，不能只從 Whisper 名稱補推 | [G1][G1]、[G5][G5]、[G6][G6] |
| `language=zh` | ✅ 語言參數使用 ISO-639-1。❓ 已讀頁未直接列出 `zh` 的服務端接受範例或允許清單 | [G2][G2] |
| 中英混說 | ❓ 未找到針對 Chinese-English code-switching 的明確支援或品質保證；多語言不等於同句混說保證 | [G1][G1]、[G5][G5]、[G6][G6] |
| 繁體／簡體輸出 | ❓ 未找到預設字體、繁體固定輸出、`zh-TW` 或獨立繁體開關的承諾 | [G1][G1]、[G2][G2] |
| Q4 詞彙偏置 | ✅ `prompt`，上限 224 tokens；同音訊語言，可提供正確拼字及上下文。❓ 未找到詞條數上限或獨立 `context_bias` | [G1][G1]、[G2][G2] |
| Q5 有無免費轉錄 | ✅ Free Plan Limits 列出上述兩個 Whisper 模型 | [G3][G3] |
| 免費 RPM／RPD | ✅ 每模型 20 RPM、2,000 RPD；限額以 organization 為單位 | [G3][G3] |
| 免費 ASH／ASD | ✅ 每模型 7,200 音訊秒／小時、28,800 音訊秒／日；兩個模型的數字相同。❓ 文件未在此證實兩模型是否共享同一音訊額度池 | [G3][G3] |
| 每日重設 | ❓ 未明載 rolling 24h 或固定午夜，也未提供時區。不可宣稱 UTC 00:00、台灣午夜，或首次請求後 24 小時 | [G3][G3] |
| 實際帳號上限 | ✅ 文件說公開表是概要，確切數字看帳號 Limits；先到任一上限都可能被限制 | [G3][G3] |

### Q6：錯誤 JSON、狀態碼與 headers

| 情境 | HTTP 與 JSON 的官方證據 | 來源 |
|---|---|---|
| 共通 JSON | ✅ 外層 `error`，內含 `message`、`type`；文件示例 type 為 `invalid_request_error`。❓ 沒有逐狀態碼的完整 type/code 對照，不能把示例 type 套到所有錯誤 | [G4][G4] |
| 無效 key | ✅ 401 Unauthorized；❓ 此情境的確切 `type`／`code` 未找到 | [G4][G4] |
| 權限不足 | ✅ 403 Forbidden；❓ 確切 `type`／`code` 未找到 | [G4][G4] |
| 速率／每日額度 | ✅ 429 Too Many Requests。❓ 分鐘、每日、音訊小時／每日超限各自的固定 message、type、code 未找到，不寫死字串辨識規則 | [G3][G3]、[G4][G4] |
| 預算／credits | ✅ 使用者設定的付費方案 spend limit 觸發 **400，code=`blocked_api_access`**。❓ 預付 credits 耗盡是否相同、其 type 與其他固定字串未找到；不可統一當成 429 | [G7][G7] |
| 過大 payload | ✅ 413 Request Entity Too Large；❓ type/code 未找到 | [G4][G4] |
| 壞音訊 | ✅ 一般 400 為無效請求語法。❓ 未找到「無法解碼／損壞音訊」專屬 400 與確切 type/code，不把一般 400 當作音訊錯誤契約 | [G4][G4] |
| 伺服器／過載 | ✅ 500、502、503；498 是 **Flex Tier Capacity Exceeded**。❓ 498 不代表已證實一般 STT 請求會回此碼；各情境 type/code 未找到 | [G4][G4] |
| Retry-After | ✅ `retry-after` 單位秒；文件說只有觸發 429 才設定 | [G3][G3] |
| Rate-limit headers | ✅ `x-ratelimit-limit-requests`、`x-ratelimit-remaining-requests`、`x-ratelimit-reset-requests` 對應 **RPD**；同名 `*-tokens` 對應 **TPM**。reset 值為 duration 範例，非時區／午夜證據。❓ 未找到 ASH／ASD 專用 reset header | [G3][G3] |

### Q7–Q9：資料、申請及連線檢查

| 題目／細項 | 查證結果 | 官方來源 |
|---|---|---|
| Q7 預設保留 | ✅ 一般 inference 預設不保留內容；平台可靠性除錯／濫用調查可暫存輸入輸出最多 30 天，法律要求例外。STT 端點列為 ZDR eligible | [G8][G8] |
| 免費／付費訓練 | ❓ 本次已讀 Your Data、Privacy Policy、現行 Services Agreement 未找到明確可引用的「Free／Paid API 音訊及逐字稿訓練」對照；不能把不保留推成絕不用於訓練 | [G8][G8]、[G9][G9]、[G10][G10] |
| ZDR | ✅ 所有客戶可在 Data Controls 啟用，組織管理員可全域或逐功能設定；排除可靠性／濫用監控內容保存，需持久化的功能會停用 | [G8][G8] |
| 人工審查 | ❓ 文件說可能調查／除錯，但沒有找到具體人員審閱音訊／逐字稿條件，不能宣稱無人審閱 | [G8][G8] |
| Privacy Policy 適用範圍 | ✅ 政策明說以 processor 身分處理的 Cloud Services Customer Data 不在該 Privacy Policy 範圍內；需看服務契約／DPA，不能拿網站 cookie 政策代替 API 政策 | [G9][G9] |
| Q8 註冊／key 頁 | ✅ Quickstart 指向 Console 建立 key；入口 `https://console.groq.com/login`、key 頁 `https://console.groq.com/keys`。直接開啟只有登入介面，未註冊驗證 | [G11][G11]、[G12][G12]、[G13][G13] |
| 免費要信用卡／手機嗎 | ✅ Billing FAQ 明載升 Developer 要付款方式。❓ 此敘述不能證明 Free 永遠不需卡；已讀頁未找到 Free 信用卡及電話驗證的明確要求／豁免 | [G14][G14]、[G11][G11] |
| Q9 低成本 key check | ✅ `GET https://api.groq.com/openai/v1/models`，Bearer key；可列 active models，不需音訊。❓ 官方未在此承諾此 GET 免費、完全不計任何 quota；「不送音訊的連通／認證檢查」是由請求契約可得的用途，不代表 STT 額度／權限已驗收 | [G2][G2]、[G15][G15] |

## 2. Mistral Voxtral transcription

### Q1：端點、認證、欄位與檔案

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 完整端點／認證 | ✅ `POST https://api.mistral.ai/v1/audio/transcriptions`；`Authorization: Bearer <MISTRAL_API_KEY>` | [M2][M2] |
| multipart | ✅ Offline 指南明載與 OpenAI 檔案轉錄請求相容，示範 OpenAI SDK 傳 `file`。❓ 同日 API reference 卻把 Request Body／curl 寫成 `application/json`，不能把該不含檔案的範例當成 multipart 實測 | [M1][M1]、[M2][M2] |
| 欄位 | ✅ `model`；音訊輸入欄位 `file`、`file_url`、`file_id`；`language`、`context_bias`、`temperature`、`diarize`、`stream`、`timestamp_granularities`。❓ reference 未標清每種音訊來源的互斥／優先順序 | [M2][M2] |
| `prompt`／`response_format` | ❓ 已讀轉錄 reference 沒有列這兩欄；不可把 OpenAI 欄位一律帶過去，也不能說未知欄一定會被拒絕或忽略 | [M2][M2] |
| 溫度 | ✅ `temperature` 型別為 number 或 null。❓ 本次 reference 未明載範圍、預設值；不可照抄 OpenAI 的 0–1 | [M2][M2] |
| 格式／檔案上限 | ✅ Known limitations 的 Audio transcription 區列 `WAV, MP3, FLAC, OGG, WEBM`、500 MB。❓ 其他格式不據此推定接受；一般 files 512 MB 不是此轉錄上限 | [M3][M3] |
| 音訊長度衝突 | ✅ STT 專頁說 Voxtral Mini Transcribe V2 支援最多 **3 小時**；Known limitations 卻寫 **60 分鐘**。❓ 官方互相衝突，本次不能確定實際服務端有效上限 | [M4][M4]、[M3][M3] |
| 16 kHz mono 16-bit WAV | ✅ WAV 容器支援。❓ 已讀 offline／reference／limitations 未明載此完整 PCM 規格組合；不能從 Realtime PCM 規格推到檔案端點 | [M1][M1]、[M2][M2]、[M3][M3] |

### Q2：模型與價格

| 模型／用途 | 查證結果 | 來源 |
|---|---|---|
| 現行檔案轉錄 | ✅ `voxtral-mini-latest`，指向 Voxtral Mini Transcribe 2；固定 ID `voxtral-mini-2602` | [M1][M1]、[M5][M5] |
| 準確 vs 速度 | ✅ 現行 offline 文件主推同一個轉錄模型；建議直接上傳檔案以加快轉錄。❓ 沒有兩個現行 multipart 模型的 accuracy/speed 分流建議 | [M1][M1] |
| 價格 | ✅ `voxtral-mini-2602` 為 $0.003／分鐘；$0.18／小時（換算） | [M5][M5] |
| 定價頁核對 | ✅ 實際開啟 `https://mistral.ai/pricing`（轉至尾斜線版本）及官方 API pricing。❓ 這兩頁本次可讀內容未提供 Voxtral 的數字表；上述數字依模型頁，不拿定價頁當未讀到數字的證據 | [M6][M6]、[M7][M7]、[M5][M5] |
| Realtime 不同模型 | ✅ `voxtral-mini-transcribe-realtime-2602` 走 WebSocket realtime 路徑。不能當成上述 multipart 模型的替代 ID | [M8][M8] |
| 舊模型 | ❓ 本次沒有證實舊 `voxtral-mini-2507` 在 2026-10-18 仍可由檔案端點呼叫；不把舊發表／歷史清單當現行可用證據 | [M1][M1]、[M5][M5] |

### Q3–Q5：中文、詞彙提示與免費層

| 題目／細項 | 查證結果 | 官方來源 |
|---|---|---|
| Q3 中文 | ✅ STT 專頁明列 Chinese，總計 13 語言。❓ 此頁未另外細分 Mandarin／其他漢語種類的支援邊界 | [M4][M4] |
| `language=zh` | ✅ 有 `language` 字串參數，可自動偵測或手動指定。❓ 已讀頁只舉 `en`，未找到 `zh` 的明確允許清單／範例 | [M1][M1]、[M2][M2] |
| 中英混說／繁簡 | ❓ 未找到 Chinese-English 同句切換的明確保證；沒有找到預設繁／簡體及強制繁體設定 | [M1][M1]、[M2][M2]、[M4][M4] |
| Q4 偏置參數／上限 | ✅ `context_bias`，`array<string>`，最多 100 個單詞或片語；以英文優化，其他語言仍為 experimental。❓ 每詞字數／token 上限、總 token 上限未找到；不是 `prompt` 的 224-token 規格 | [M1][M1]、[M2][M2] |
| 偏置的 SDK 差異 | ✅ OpenAI SDK 沒有原生 Mistral 專屬欄位，官方例子用 `extra_body` 傳 `context_bias`／`diarize` | [M1][M1] |
| Q5 免費是否存在 | ✅ 官方說 Free mode 預設啟用 API，有 included monthly usage。❓ 未找到公開、固定且明確保證 Voxtral 對所有新 Free 帳號可用的配額表 | [M9][M9]、[M10][M10] |
| RPM／RPD／ASH／ASD | ❓ 已讀官方公開頁沒有列出 Voxtral Free 的確切數字；不可填入論壇測量值。✅ Audio limits 可包含「音訊秒／分鐘」與「音訊秒／月」，確切值看組織 Limits | [M9][M9] |
| 日限額何時 reset | ❓ 未找到每日限額是否存在、rolling 或固定時間及其時區；月額度也不能換算成每日可用額度 | [M9][M9] |
| key 與方案 | ✅ key 依 Workspace，其 quota、rate limits、資源也依 Workspace；key 不是獨立的 Free／Paid 類型，會使用組織方案及 pay-as-you-go 設定 | [M11][M11] |

### Q6：錯誤 JSON、狀態碼與 headers

| 情境 | 查證結果 | 來源 |
|---|---|---|
| 共通 JSON | ✅ **根層** `object="error"`、`message`、`type`、`param`、`code`；不是 Groq 那種外包 `error`。示例 type=`invalid_request_error`、code=`unknown_model`；列出的類別還有 `authentication_error`、`rate_limit_error`、`server_error` | [M12][M12] |
| 無效 key／權限 | ✅ glossary 列 401 Unauthorized、403 Forbidden。❓ 對應每種認證／權限原因的確切 type/code 未找到，不能把類別列表當逐碼映射 | [M12][M12] |
| Rate limit | ✅ 429 Too Many Requests，Known limitations 明說 rate limits 超限回 429。❓ 逐分鐘／月音訊額度對應字串及 code 未找到 | [M12][M12]、[M3][M3] |
| credits／配額耗盡 | ✅ glossary 有 402 Payment required。❓ 本次可讀內容沒有明載「何種 credits／方案額度」一定對應 402，或哪些仍回 429；沒有足夠證據可靠區分耗盡與暫時限流的固定 code | [M12][M12]、[M9][M9] |
| payload 太大 | ❓ glossary 未列 413，也未找到音訊過大專屬 JSON/type/code；500 MB 限制不等於已證實超限回 413 | [M12][M12]、[M3][M3] |
| 壞音訊／參數 | ✅ 有一般 400 Bad request、422 Validation error。❓ 沒有音訊解碼失敗的具體狀態碼與 code 契約 | [M12][M12]、[M2][M2] |
| 伺服器／過載 | ✅ 500、502、503、504；列為可考慮指數退避的暫時錯誤。❓ 個別精確 code/type、498 未找到 | [M12][M12] |
| Headers | ✅ Known limitations 建議看 `X-RateLimit-Remaining`。❓ 已讀頁未找到 `Retry-After` 是否必回、`x-ratelimit-reset-*` 的名稱／單位及各配額映射 | [M3][M3]、[M12][M12] |

### Q7–Q9：資料、申請及連線檢查

| 題目／細項 | 查證結果 | 官方來源 |
|---|---|---|
| Q7 保留多久 | ❓ 一般 retention help 頁只說依處理期間及法律義務保存，未給此無狀態音訊端點的統一非 ZDR 保存天數。不能把 Files API 保存 30 天當成直接轉錄的保留期 | [M13][M13]、[M3][M3] |
| 免費訓練 | ✅ Help 的 Studio Free mode 說可用輸入／輸出訓練，使用者可 opt out | [M14][M14] |
| 付費訓練 | ✅ 同頁 Pay-as-you-go 只明說使用者可隨時 opt out。❓ 沒有足以聲稱「只要付費就預設不訓練」的文字；不沿用舊政策印象 | [M14][M14] |
| API opt-out 路徑 | ✅ Admin → Privacy → Anonymous improvement data 關閉；與 Vibe 的訓練開關分開 | [M15][M15] |
| ZDR | ✅ 僅 pay-as-you-go、須申請審核，支援 `/v1/audio/transcriptions`；不涵蓋 `/v1/files` 等 stateful APIs。ZDR 與訓練 opt-out 是不同控制 | [M16][M16] |
| 人工審查 | ❓ 已讀資料／訓練／ZDR help 未找到音訊與逐字稿人員審閱的明確條件／豁免 | [M13][M13]、[M14][M14]、[M16][M16] |
| Q8 註冊／keys 入口 | ✅ 官方入門指向 `https://console.mistral.ai/`，登入／建立帳號後至側欄 API Keys。❓ 猜測式直連 `https://console.mistral.ai/api-keys` 本次抓取失敗，故不宣稱它是已確認的新介面深連結 | [M10][M10]、[M17][M17] |
| 免費信用卡／電話 | ✅ 官方 quickstart 明載 Free mode 不需要信用卡。❓ 已讀頁未說電話驗證是否必需；「未提到」不等於不需要 | [M10][M10] |
| Q9 key check | ✅ `GET https://api.mistral.ai/v1/models`，Bearer key，可列模型。❓ 文件未明載此 GET 的費用／quota 豁免；可作不傳音訊的認證檢查，但不證明 audio quota 或 Voxtral 權限可用 | [M18][M18] |

## 3. OpenAI audio transcriptions

### Q1：端點、認證、欄位與檔案

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 完整端點／認證 | ✅ `POST https://api.openai.com/v1/audio/transcriptions`；`Authorization: Bearer <OPENAI_API_KEY>`；`multipart/form-data` | [O2][O2] |
| 基本欄位 | ✅ 必填 `file`、`model`；選填 `language`、`prompt`、`response_format`、`temperature`，但適用性依模型；❓ 沒有 `context_bias` 欄 | [O2][O2] |
| 新模型語言欄位 | ✅ **`gpt-transcribe` 使用 `languages` 取代 `language`，兩個不要同送**；multipart 例子為 `languages[]`。`keywords[]` 為字詞提示 | [O1][O1]、[O2][O2] |
| `response_format` | ✅ reference 列 `json,text,srt,verbose_json,vtt,diarized_json`；`gpt-4o-transcribe`／mini 只支援 `json`；diarize 支援 `json,text,diarized_json`。✅ `gpt-transcribe` quickstart 預設回 JSON。❓ reference 沒給新模型完整格式矩陣，不能假定全部格式可用 | [O2][O2]、[O1][O1] |
| 溫度 | ✅ reference：`temperature` 0–1；0 時可能按 log probability 閾值自動調高，不等於絕對 deterministic。❓ 新模型未另列完整支援矩陣 | [O2][O2] |
| 接受格式 | ✅ reference：`flac,mp3,mp4,mpeg,mpga,m4a,ogg,wav,webm`。指南只列其中七種，未列 FLAC／OGG；此處分別保留兩頁差異 | [O2][O2]、[O1][O1] |
| 最大檔案 | ✅ 25 MB；大錄音需壓縮或切塊 | [O1][O1] |
| 16 kHz mono 16-bit WAV | ✅ WAV 格式支援。❓ 本次檔案轉錄文件未明載完整 sample rate／channels／bit depth 組合；Realtime 的 PCM 規格不可替代檔案 API 證據 | [O1][O1]、[O2][O2] |

### Q2：目前模型與價格

| 檔案轉錄模型 ID | 官方定位／價格證據 | USD／分鐘 | USD／小時 | 來源 |
|---|---|---:|---:|---|
| ✅ `gpt-transcribe` | ✅ 現行一般檔案轉錄推薦，高準確度；按音訊分鐘 | ✅ 0.0045 | ✅ 0.27（換算） | [O1][O1]、[O3][O3]、[O4][O4] |
| ✅ `gpt-4o-transcribe` | ✅ 仍列於 create reference；定價頁為 estimated cost | ✅ 約 0.006 | ✅ 約 0.36（換算） | [O2][O2]、[O3][O3] |
| ✅ `gpt-4o-mini-transcribe` | ✅ 仍列於 create reference；較低估計單價 | ✅ 約 0.003 | ✅ 約 0.18（換算） | [O2][O2]、[O3][O3] |
| ✅ `gpt-4o-mini-transcribe-2025-12-15` | ✅ reference 明列固定 snapshot；❓ 本次沒有讀到此 snapshot 獨立分鐘價格，不能只按 alias 自動套價 | ❓ | ❓ | [O2][O2]、[O6][O6] |
| ✅ `gpt-4o-mini-transcribe-2025-03-20` | ✅ mini 模型頁「available snapshots」仍列出；❓ create reference 的具名列表未列它，本次未實際呼叫驗證 | ❓ | ❓ | [O6][O6]、[O2][O2] |
| ✅ `whisper-1` | ✅ Whisper V2；模型頁按分鐘定價 | ✅ 0.006 | ✅ 0.36（換算） | [O2][O2]、[O7][O7] |
| ✅ `gpt-4o-transcribe-diarize` | ✅ 說話人標記專用；模型頁列 audio input $2.50／1M tokens、output $10／1M tokens；❓ 本次未找到其獨立分鐘／小時估價，不把一般 transcribe 價格移植過來 | ❓ | ❓ | [O8][O8]、[O3][O3] |

✅ 準確度／一般用途依現行指南先用 `gpt-transcribe`；說話人標記才用 diarize。❓ 已讀頁沒有所有檔案模型的統一 latency 排名，不能只按 mini 名稱宣稱最快。模型頁／reference 列示不是實際帳號列舉結果。[O1][O1]、[O4][O4]、[O6][O6]

### Q3–Q5：中文、詞彙提示與免費層

| 題目／細項 | 查證結果 | 官方來源 |
|---|---|---|
| Q3 中文／Mandarin | ✅ `gpt-transcribe` 模型頁明載 multilingual audio／code-switching。❓ 本次現行指南及 reference 沒有直接列出 Mandarin 與完整語言清單，不以其他語音合成端點的中文清單代替 | [O4][O4]、[O1][O1]、[O2][O2] |
| `language=zh` | ✅ 舊模型語言欄位採 ISO-639-1；新模型有 `languages`。❓ 已讀轉錄頁未直接列 `zh` 範例或完整允許清單；`gpt-transcribe` 不應共用一律 `language=zh` 的送法 | [O2][O2]、[O1][O1] |
| 中英混說 | ✅ 新模型明說支援多語言提示與 code-switching。❓ 文件未單列 Chinese-English 配對的品質承諾或錯誤率，不能把 generic 支援當已驗證中文混說品質 | [O4][O4] |
| 繁體／簡體 | ✅ 指南說 prompt 可引導 preferred writing system。❓ 未明載中文預設繁／簡、強制繁體保證或特定繁體欄位；風格提示不等於輸出保證 | [O1][O1] |
| Q4 舊模型 prompt | ✅ `prompt` 應與音訊語言一致；`whisper-1` 最多 224 tokens；4o transcribe／mini 支援 prompt；diarize 不支援 | [O2][O2]、[O1][O1] |
| 新模型偏置 | ✅ `gpt-transcribe`：`prompt` 非結構上下文、`keywords` 詞句提示、`languages` 預期語言；keywords 是 hints，不強制輸出。每詞一行，不能含 `<`、`>`、CR、LF；違反或 prompt 過長會拒絕整個請求 | [O1][O1]、[O2][O2] |
| 偏置數量限制 | ❓ 已讀頁未列 `gpt-transcribe` 的 prompt token 數字、keywords 數量／總 token 上限，也未列 4o prompt 上限；不可把 Whisper 的 224 tokens 套到全部模型 | [O1][O1]、[O2][O2] |
| Q5 Free 是否支援 | ✅ `gpt-transcribe`、4o transcribe、mini、diarize 模型頁皆列 Free「Not supported」。✅ **Whisper 模型頁卻列 Free 3 RPM／200 RPD**。❓ 這是使用層速率表，不足證明每個新帳號獲得免費音訊 credits 或零費用轉錄 | [O4][O4]、[O5][O5]、[O6][O6]、[O7][O7]、[O8][O8] |
| Free 音訊秒／時、日 | ❓ 已讀模型表未列 ASH／ASD；不能把 RPM／RPD 換成音訊秒 | [O4][O4]、[O7][O7] |
| 每日 reset | ❓ 未找到 Whisper RPD 的 rolling／固定重設時間與時區；不可假設 UTC 午夜 | [O7][O7]、[O9][O9] |

### Q6：錯誤 JSON、狀態碼與 headers

| 情境 | 查證結果 | 來源 |
|---|---|---|
| JSON 格式 | ✅ 錯誤文件明確要求檢查 `error.code`、`error.type`。❓ 已讀通用錯誤頁沒有涵蓋本題每一情境的完整 JSON 範本／欄位 nullability，因此不捏造完整逐碼範例 | [O10][O10] |
| 無效 key | ✅ 401 Incorrect API key；也列 organization membership／IP allowlist 等 401 原因。❓ 此情境的固定 JSON type/code 未找到 | [O10][O10] |
| 權限／403 | ✅ 文件列 403 Country/region/territory not supported；SDK 列 PermissionDeniedError 為沒有資源存取權。❓ 一般權限拒絕對應的固定 body type/code 未找到 | [O10][O10] |
| 一般速率 | ✅ 429 rate limit reached。❓ 現行通用錯誤表未明列一般轉錄限流 code 必為 `rate_limit_exceeded`；rate-limit guide 中該字串出現在舊 **video** 遷移說明，不能當現行音訊契約 | [O10][O10]、[O9][O9] |
| 流量突增 | ✅ 429；type=`rate_limit_error`、code=`slow_down`，即使未到 RPM／TPM 上限也可能發生 | [O10][O10] |
| credits／quota 耗盡 | ✅ 429 code=`credit_balance_exhausted`；其他 429 為 `organization_spend_limit_exceeded`、`project_spend_limit_exceeded`、`organization_usage_limit_exceeded`。較廣的 type 仍可為 `insufficient_quota`；需修正餘額／限額，重試不會恢復 | [O10][O10] |
| payload 過大 | ❓ 檔案 25 MB 上限有證據，但本次錯誤頁未找到轉錄超限一定回 413 及其 type/code | [O1][O1]、[O10][O10] |
| 壞音訊／400 | ✅ SDK 說 BadRequestError 涵蓋 malformed／invalid request。❓ 未找到損壞音訊的固定 HTTP／type／code，不捏造 `invalid_audio` 等字串 | [O10][O10]、[O2][O2] |
| 伺服器／過載 | ✅ 500 伺服器錯誤；503 暫時模型過載，type=`service_unavailable_error`、code=`server_is_overloaded`。❓ 500 固定 type/code、498 未找到 | [O10][O10] |
| Retry-After | ✅ 暫時 429／過載 503 **可能**附 `Retry-After`，為最低等待秒數；不是每次必有，也不表示 billing/quota 可靠重試解決 | [O9][O9] |
| Reset headers | ✅ `x-ratelimit-limit/remaining/reset-requests`、`x-ratelimit-limit/remaining/reset-tokens`；reset 範例 `1s`／`6m0s`。另有 project-token 類；❓ 未找到轉錄專屬每日音訊秒 reset header | [O9][O9] |

### Q7–Q9：資料、申請及連線檢查

| 題目／細項 | 查證結果 | 官方來源 |
|---|---|---|
| Q7 保留期 | ✅ **端點專表** `/v1/audio/transcriptions`：training=`No`、abuse monitoring retention=`None`、application state retention=`None`、ZDR eligible=`Yes`。不能拿同頁一般「最多 30 天」覆蓋此端點列 | [O11][O11] |
| 免費／付費訓練 | ✅ API 資料預設不用於訓練／改進，除非明確 opt in；該政策未以是否付費區分。免費促銷與自願資料分享不可混為一談 | [O11][O11] |
| ZDR 申請 | ✅ 需事先核准、符合資格與附加要求，可詢問 sales；不是所有人自行開即可取得 | [O11][O11] |
| 人工審查 | ✅ 同頁有 Safety Retention 條款，符合特定條件時可保留及人工審查；但端點表將轉錄的 Private Retention with PSP／Safety Retention eligible 列為 `No`。❓ 不據一般條款斷言此音訊端點一定被人審閱，也未找到可概括所有法律／安全例外的「永不人工審查」保證 | [O11][O11] |
| Q8 signup／keys | ✅ 官方錯誤文件提供建立新 key 的 platform 連結；本次開啟 `https://platform.openai.com/signup` 與 `https://platform.openai.com/api-keys`，但皆未回傳可讀登入後內容。❓ 本次未驗證完整註冊流程 | [O10][O10]、[O12][O12]、[O13][O13] |
| 電話驗證 | ✅ 官方 help 明說：首次建立 API key 需要 phone verification，後續 key 不需；ChatGPT 註冊免電話不代表 API 免電話 | [O14][O14] |
| Free 信用卡／credits | ❓ 已讀官方頁未證實一律免信用卡且附免費轉錄 credits；Whisper Free 速率表不是贈額政策 | [O7][O7]、[O12][O12] |
| Q9 key check | ✅ `GET https://api.openai.com/v1/models`，Bearer key；可取得模型列表，不需傳音訊。❓ 官方頁未明載此 GET 的計費／所有配額豁免；只能驗證該 GET 的存取，不能證明 STT 餘額與權限 | [O15][O15] |

## 4. 共用 OpenAI-compatible client 的可行範圍

✅ 三家文件均支持「檔案 → 轉錄端點 → JSON 的 `text`」基本流程；Mistral 明確示範 OpenAI SDK 改 base URL／model 的用法。這足以支持共用 HTTP/multipart transport 與文字結果介面的設計判斷，**不等於三家欄位、錯誤及隱私契約相同，也不是本次已實測的相容性結論**。[G2][G2]、[M1][M1]、[M2][M2]、[O1][O1]、[O2][O2]

以下為依上述官方契約整理的工程參數表；✅ 代表差異有文件依據，❓ 代表 adapter 不應憑空固定其值。

| 必須參數化的差異 | Groq | Mistral | OpenAI | 證據 |
|---|---|---|---|---|
| base URL／key | ✅ `https://api.groq.com/openai/v1`／Groq key | ✅ `https://api.mistral.ai/v1`／Mistral key | ✅ `https://api.openai.com/v1`／OpenAI key | [G2][G2]、[M1][M1]、[O2][O2] |
| model ID／能力 | ✅ 兩 Whisper ID | ✅ `voxtral-mini-latest`／`voxtral-mini-2602` | ✅ `gpt-transcribe`、4o 家族、Whisper 等，逐模型能力不同 | [G2][G2]、[M5][M5]、[O2][O2] |
| 音訊來源欄位 | ✅ `file`／`url` | ✅ `file`／`file_url`／`file_id`；後兩者不屬 OpenAI SDK 基本檔案介面 | ✅ 基本檔案轉錄用 `file` | [G2][G2]、[M1][M1]、[M2][M2]、[O2][O2] |
| language vs languages | ✅ 單一 `language` | ✅ 單一 `language` | ✅ 新 `gpt-transcribe` 用 `languages[]`；舊模型用 `language` | [G2][G2]、[M2][M2]、[O1][O1] |
| 偏置欄位／序列化 | ✅ `prompt` 字串 | ✅ `context_bias` 字串陣列；SDK 用 `extra_body` | ✅ `prompt`；新模型另有 `keywords[]` | [G1][G1]、[M1][M1]、[O1][O1] |
| 偏置上限／語言 | ✅ 224 tokens、同音訊語言 | ✅ 100 詞／片語、英文優化 | ✅ Whisper 224 tokens；diarize 無 prompt；新模型 keyword 字元限制，數量上限 ❓ | [G1][G1]、[M1][M1]、[O1][O1] |
| `response_format` | ✅ 可送 `json` | ❓ reference 未列，基本路徑應省略；成功物件有 `text` | ✅ 依模型決定；新模型預設 JSON，4o／mini 只 JSON | [G2][G2]、[M2][M2]、[O1][O1]、[O2][O2] |
| `temperature` | ✅ 0–1／預設 0 | ✅ 有欄位；範圍／預設 ❓ | ✅ reference 0–1；逐模型支援需保留能力判斷 | [G2][G2]、[M2][M2]、[O2][O2] |
| 格式／檔案／時間 | ✅ 25 MB attachment；方案總上限有差異；10 秒最低計費 | ✅ 500 MB；60 分鐘 vs 3 小時衝突 ❓ | ✅ 25 MB；格式表依 reference | [G1][G1]、[M3][M3]、[M4][M4]、[O1][O1]、[O2][O2] |
| 成功 JSON 額外欄位 | ✅ `text` 外有 `x_groq` 等 | ✅ `text` 外有 model／language／usage／segments | ✅ `text` 外可有 languages／usage／logprobs／segments | [G2][G2]、[M2][M2]、[O2][O2] |
| timestamps／diarization／stream | ✅ timestamps 要 `verbose_json`；欄名 `timestamp_granularities[]` | ✅ `diarize`；timestamps 與 `language` 不相容；stream 是另一可選路徑 | ✅ 依模型；diarize 專用格式、長音訊 chunking，Whisper 不支援 stream | [G2][G2]、[M1][M1]、[O2][O2] |
| 錯誤外層／分類 | ✅ `error.message/type`；預算封鎖為 400 | ✅ 根層 `message/type/code`，402 有列但耗盡映射 ❓ | ✅ `error.code/type`；多種 billing 429，過載 503 | [G4][G4]、[G7][G7]、[M12][M12]、[O10][O10] |
| backoff／reset | ✅ request headers 是 RPD；token headers 是 TPM | ✅ `X-RateLimit-Remaining`；reset 詳情 ❓ | ✅ request/token/project-token reset；429／503 可能 Retry-After | [G3][G3]、[M3][M3]、[O9][O9] |
| 配額／價格 UI | ✅ 免費 ASH／ASD，付費最短 10 秒計費 | ✅ 組織／Workspace quota；音訊秒／分鐘與月；exact free ❓ | ✅ 依模型／使用層；Free rate 表不等於免費 credits；固定與 estimated 價格不同 | [G1][G1]、[G3][G3]、[M9][M9]、[M11][M11]、[O3][O3]、[O7][O7] |
| 隱私同意／控制 | ✅ 自助 ZDR；訓練細節本次 ❓ | ✅ Free 可訓練、opt-out；ZDR 只 PAYG 且需審核 | ✅ API 預設不訓練；轉錄端點保留 None；ZDR 需資格 | [G8][G8]、[M14][M14]、[M16][M16]、[O11][O11] |
| 無音訊 key check | ✅ `/models` | ✅ `/models` | ✅ `/models` | [G2][G2]、[M18][M18]、[O15][O15] |

**工程結論（文件綜合，非官方產品保證）：**可共用 multipart POST 與讀取 `text` 的核心；最小共同請求只包含各家的 `file`、`model` 與 Bearer 認證。其餘欄位由 provider＋model 能力表選擇性加入。不可把 `prompt`、`language`、`response_format=json`、`temperature=0` 無差別送給三家；錯誤 parser 至少要支援根層與 `error` 外層兩種形狀，billing 類不可直接套暫時限流重試。這些設計約束來自表列差異；實作及實際連線測試不在本次範圍。

✅ Mistral 的官方原文還特別說：OpenAI SDK compatibility 供快速測試與原型，正式使用建議 Mistral SDK 取得完整功能。因此「共用自有 HTTP transport」與「永久綁定 OpenAI SDK 的所有型別」是不同決策。[M1][M1]

## 5. 尚未得到官方答案、不可預設的項目

| 未決事項 | 本次結果與下一個證據門檻 |
|---|---|
| 三家每日 reset 的固定時間／時區 | ❓ 公開文件不足；不能因 header 有 duration 就判定 rolling 或午夜。需官方書面確認 |
| 16 kHz mono 16-bit WAV 完整規格 | ❓ 三家皆接受 WAV；Groq 明載 16 kHz mono，但 16-bit 完整組合仍無直接文件保證。需官方規格或另行獲准的音訊測試 |
| 中文繁體／同句中英品質 | ❓ 沒有保證繁體的契約；多語言／code-switching 文件不能代替真人語料驗收 |
| 每種錯誤的精確 body | ❓ 官方多只列通用狀態／示例；不補寫網路流傳的 `invalid_api_key`、`invalid_audio`、Mistral 數字 code 或 Groq 每日限額 message |
| Mistral 音訊長度與免費可用額度 | ❓ 官方長度衝突，公開頁無確切 Free Voxtral 配額；需官方確認與帳號 Limits 讀回 |
| GET models 的絕對零費用／零配額 | ❓ 三家皆有 authenticated GET，不需要音訊；文件未明載全面計費及 quota 豁免。也不能用成功 GET 證明帳上有推論 credits |

## 6. 官方來源索引與抓取紀錄

以下編號可供逐列核查。所有列入來源均於本次透過網頁工具實際開啟；非搜尋摘要單獨作證。登入頁／抓取失敗另外標出，不當成其內部政策已讀取。重導列保留原請求與落點。

### Groq

| 編號 | 官方 URL／頁面 | 讀取狀態 |
|---|---|---|
| G1 | <https://console.groq.com/docs/speech-to-text> | ✅ 指南、模型價格、檔案及 prompting |
| G2 | <https://console.groq.com/docs/api-reference> | ✅ transcriptions、models 欄位與 curl |
| G3 | <https://console.groq.com/docs/rate-limits> | ✅ Free 表、headers |
| G4 | <https://console.groq.com/docs/errors> | ✅ HTTP 狀態與 JSON 示例 |
| G5 | <https://console.groq.com/docs/model/whisper-large-v3> | ✅ 模型頁 |
| G6 | <https://console.groq.com/docs/model/whisper-large-v3-turbo> | ✅ 模型頁 |
| G7 | <https://console.groq.com/docs/spend-limits> | ✅ 400／blocked_api_access |
| G8 | <https://console.groq.com/docs/your-data> | ✅ retention、ZDR |
| G9 | <https://groq.com/privacy-policy> | ✅ 政策適用範圍 |
| G10 | <https://console.groq.com/docs/legal/services-agreement> | ✅ 現行服務契約；未作未找到訓練承諾的正面證據 |
| G11 | <https://console.groq.com/docs/quickstart> | ✅ key 入門 |
| G12 | <https://console.groq.com/login> | ✅ 僅公開登入介面 |
| G13 | <https://console.groq.com/keys> | ✅ 僅公開登入介面 |
| G14 | <https://console.groq.com/docs/billing-faqs> | ✅ 升級與付款條件 |
| G15 | <https://console.groq.com/docs/models> | ✅ 現行模型與 GET models |

### Mistral

| 編號 | 官方 URL／頁面 | 讀取狀態 |
|---|---|---|
| M1 | <https://docs.mistral.ai/studio/audio/speech_to_text/offline_transcription> | ✅ 指南、context_bias、相容層 |
| M2 | <https://docs.mistral.ai/api/endpoint/audio/transcriptions> | ✅ request／response reference |
| M3 | <https://docs.mistral.ai/resources/known-limitations> | ✅ Audio transcription、rate limits |
| M4 | <https://docs.mistral.ai/studio/audio/speech_to_text> | ✅ Chinese、3 小時；舊 <https://docs.mistral.ai/capabilities/audio_transcription> 重導至此 |
| M5 | <https://docs.mistral.ai/models/voxtral-mini-transcribe-26-02> | ✅ ID、GA、$0.003／min |
| M6 | <https://mistral.ai/pricing/> | ✅ 原請求 <https://mistral.ai/pricing> 重導至此；未讀到 Voxtral 數字表 |
| M7 | <https://docs.mistral.ai/inference/pricing> | ✅ API pricing 頁；未讀到 Voxtral 數字表 |
| M8 | <https://docs.mistral.ai/studio/audio/speech_to_text/realtime_transcription> | ✅ realtime 型號與不同 transport |
| M9 | <https://docs.mistral.ai/admin/billing-usage/usage-limits> | ✅ Free mode、audio limits 類別 |
| M10 | <https://docs.mistral.ai/getting-started/quickstarts/studio/activate-and-generate-api-key> | ✅ 免費免卡與 Console 操作 |
| M11 | <https://docs.mistral.ai/admin/identity-access/api-keys> | ✅ key scope／方案 |
| M12 | <https://docs.mistral.ai/resources/error-glossary> | ✅ HTTP 列表與根層 JSON |
| M13 | <https://help.mistral.ai/en/articles/347628-how-long-do-you-store-my-data> | ✅ retention help；沒有音訊天數 |
| M14 | <https://help.mistral.ai/en/articles/347617-do-you-use-my-user-data-to-train-your-artificial-intelligence-models> | ✅ 2026-08-31，Free／PAYG |
| M15 | <https://help.mistral.ai/en/articles/455207-can-i-opt-out-of-my-input-or-output-data-being-used-for-training> | ✅ 2026-09-03，API 與 Vibe 分開 opt-out |
| M16 | <https://help.mistral.ai/en/articles/347612-can-i-activate-zero-data-retention-zdr> | ✅ 2026-08-12，PAYG、支援端點與申請 |
| M17 | <https://console.mistral.ai/api-keys> | ❓ 嘗試抓取失敗；Console 首頁入口由 M10 官方文件連結確認 |
| M18 | <https://docs.mistral.ai/api/endpoint/models> | ✅ GET models／Bearer |

### OpenAI

| 編號 | 官方 URL／頁面 | 讀取狀態 |
|---|---|---|
| O1 | <https://developers.openai.com/api/docs/guides/speech-to-text> | ✅ 現行 File transcription；舊 <https://platform.openai.com/docs/guides/speech-to-text> 重導至此 |
| O2 | <https://developers.openai.com/api/reference/resources/audio/subresources/transcriptions/methods/create> | ✅ createTranscription |
| O3 | <https://developers.openai.com/api/docs/pricing> | ✅ Transcription and speech generation 價格 |
| O4 | <https://developers.openai.com/api/docs/models/gpt-transcribe> | ✅ 模型、code-switching、價格、Free 不支援 |
| O5 | <https://developers.openai.com/api/docs/models/gpt-4o-transcribe> | ✅ 模型與 Free 不支援 |
| O6 | <https://developers.openai.com/api/docs/models/gpt-4o-mini-transcribe> | ✅ snapshots 與 Free 不支援 |
| O7 | <https://developers.openai.com/api/docs/models/whisper-1> | ✅ 分鐘價格、Free 速率表 |
| O8 | <https://developers.openai.com/api/docs/models/gpt-4o-transcribe-diarize> | ✅ token 價格與 Free 不支援 |
| O9 | <https://developers.openai.com/api/docs/guides/rate-limits> | ✅ headers 與錯誤遷移說明 |
| O10 | <https://developers.openai.com/api/docs/guides/error-codes> | ✅ billing codes／429／503 |
| O11 | <https://developers.openai.com/api/docs/guides/your-data> | ✅ 端點 retention 表與控制條件 |
| O12 | <https://platform.openai.com/signup> | ❓ 開啟但無可讀內容，未驗證註冊流程 |
| O13 | <https://platform.openai.com/api-keys> | ❓ 開啟但無可讀內容，未讀取帳號／金鑰 |
| O14 | <https://help.openai.com/en/articles/8983040-what-does-phone-verification-look-like> | ✅ 首次 API key 電話驗證 |
| O15 | <https://developers.openai.com/api/reference/resources/models/methods/list> | ✅ GET models |

## 7. 交付檢查

本報告僅變更新增的這個 Markdown 檔。完成後重新讀取，檢查三家 Q1–Q9 覆蓋、表格欄數、引用定義、官方網域與敏感 key 字串；價格換算亦獨立重算。這是文件與來源完整性的輕量檢查，**不是實際 API、註冊、音訊品質或相容性完整驗收**。未找到的事項仍保留 ❓，未以第三方、記憶或來源未明的常識補齊。

[G1]: https://console.groq.com/docs/speech-to-text
[G2]: https://console.groq.com/docs/api-reference
[G3]: https://console.groq.com/docs/rate-limits
[G4]: https://console.groq.com/docs/errors
[G5]: https://console.groq.com/docs/model/whisper-large-v3
[G6]: https://console.groq.com/docs/model/whisper-large-v3-turbo
[G7]: https://console.groq.com/docs/spend-limits
[G8]: https://console.groq.com/docs/your-data
[G9]: https://groq.com/privacy-policy
[G10]: https://console.groq.com/docs/legal/services-agreement
[G11]: https://console.groq.com/docs/quickstart
[G12]: https://console.groq.com/login
[G13]: https://console.groq.com/keys
[G14]: https://console.groq.com/docs/billing-faqs
[G15]: https://console.groq.com/docs/models
[M1]: https://docs.mistral.ai/studio/audio/speech_to_text/offline_transcription
[M2]: https://docs.mistral.ai/api/endpoint/audio/transcriptions
[M3]: https://docs.mistral.ai/resources/known-limitations
[M4]: https://docs.mistral.ai/studio/audio/speech_to_text
[M5]: https://docs.mistral.ai/models/voxtral-mini-transcribe-26-02
[M6]: https://mistral.ai/pricing/
[M7]: https://docs.mistral.ai/inference/pricing
[M8]: https://docs.mistral.ai/studio/audio/speech_to_text/realtime_transcription
[M9]: https://docs.mistral.ai/admin/billing-usage/usage-limits
[M10]: https://docs.mistral.ai/getting-started/quickstarts/studio/activate-and-generate-api-key
[M11]: https://docs.mistral.ai/admin/identity-access/api-keys
[M12]: https://docs.mistral.ai/resources/error-glossary
[M13]: https://help.mistral.ai/en/articles/347628-how-long-do-you-store-my-data
[M14]: https://help.mistral.ai/en/articles/347617-do-you-use-my-user-data-to-train-your-artificial-intelligence-models
[M15]: https://help.mistral.ai/en/articles/455207-can-i-opt-out-of-my-input-or-output-data-being-used-for-training
[M16]: https://help.mistral.ai/en/articles/347612-can-i-activate-zero-data-retention-zdr
[M17]: https://console.mistral.ai/api-keys
[M18]: https://docs.mistral.ai/api/endpoint/models
[O1]: https://developers.openai.com/api/docs/guides/speech-to-text
[O2]: https://developers.openai.com/api/reference/resources/audio/subresources/transcriptions/methods/create
[O3]: https://developers.openai.com/api/docs/pricing
[O4]: https://developers.openai.com/api/docs/models/gpt-transcribe
[O5]: https://developers.openai.com/api/docs/models/gpt-4o-transcribe
[O6]: https://developers.openai.com/api/docs/models/gpt-4o-mini-transcribe
[O7]: https://developers.openai.com/api/docs/models/whisper-1
[O8]: https://developers.openai.com/api/docs/models/gpt-4o-transcribe-diarize
[O9]: https://developers.openai.com/api/docs/guides/rate-limits
[O10]: https://developers.openai.com/api/docs/guides/error-codes
[O11]: https://developers.openai.com/api/docs/guides/your-data
[O12]: https://platform.openai.com/signup
[O13]: https://platform.openai.com/api-keys
[O14]: https://help.openai.com/en/articles/8983040-what-does-phone-verification-look-like
[O15]: https://developers.openai.com/api/reference/resources/models/methods/list
