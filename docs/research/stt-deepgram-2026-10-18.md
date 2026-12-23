# Deepgram 預錄音訊轉錄 API 官方文件查證

查證日：2026-10-18（Asia/Taipei）。範圍：macOS 聽寫工具將數秒至數分鐘、記憶體中的 16 kHz／mono／16-bit PCM WAV 送至預錄音訊 API；使用者以台灣華語及中英混說為主。

## 讀法與證據邊界

- ✅：本次即時開啟的官方頁面明載；不是實際 API、帳號或辨識品質驗收。
- ⚠️：只有第三方證據。本報告未使用第三方來源，因此不以此補答案。
- ❓：已讀官方頁未找到、抓取失敗或證據不足；不表示功能不存在。
- 每列來源編號連至精確官方 URL，文末保留完整索引。只使用 Deepgram 開發文件、定價、privacy／terms；搜尋摘要不單獨作證。Console 路徑依官方文件連結記錄，未登入。
- 已先閱讀同目錄的 `stt-openai-compatible-2026-10-18.md`，沿用逐題表格及未知項目分開標記的方式。沒有註冊、建立 key、傳送音訊或呼叫付費推論。所有價格為 USD。

## 1. Deepgram speech-to-text

### Q1：端點、認證、音訊 body、限制與格式

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 完整預錄端點 | ✅ `POST https://api.deepgram.com/v1/listen` | [D1][D1] |
| API key 認證 | ✅ `Authorization: Token <API_KEY>`；Bearer 用於 JWT，不能把一般 API key 的送法直接改為 Bearer | [D1][D1]、[D20][D20] |
| 直接傳 WAV | ✅ `Content-Type: audio/wav`；body 是完整 WAV bytes，官方 curl 用 `--data-binary @youraudio.wav`，不是 multipart 的 `file` 欄位 | [D2][D2] |
| 遠端 URL 的不同送法 | ✅ JSON body 的 `url` 搭配 `application/json`；不要把這種 Content-Type 套到本題的 WAV bytes | [D1][D1] |
| 檔案上限 | ✅ 最大 **2 GB**；官方未在此換算成 GiB | [D2][D2] |
| 時間上限 | ✅ Nova／Base／Enhanced 的**處理時間**超過 10 分鐘、Whisper 超過 20 分鐘會回 504。❓ 未找到獨立、通用的最大「音訊時長」數字；處理時間不等於錄音長度 | [D2][D2] |
| 常見格式 | ✅ MP3、MP4、MP2、AAC、WAV、FLAC、PCM、M4A、Ogg、Opus、WebM；頁面說支援超過 100 種格式／編碼，並建議新來源先抽樣驗證 | [D3][D3] |
| 16-bit PCM WAV | ✅ encoding 頁明列 `linear16` 為 16-bit、little-endian、signed PCM WAV | [D4][D4] |
| 16 kHz mono 完整組合 | ✅ 文件提供 WAV／PCM、聲道及採樣率設定契約。❓ 已讀頁未逐字保證 **16 kHz＋mono＋16-bit WAV** 這個完整組合，本次沒有實測，不把一般 WAV 支援當完整驗收 | [D3][D3]、[D4][D4]、[D5][D5]、[D24][D24] |
| WAV 是否送 encoding／sample_rate | ✅ containerized 音訊應省略 `encoding`、`sample_rate`，由容器描述；不要把 headerless PCM 的參數規則套到完整 WAV | [D5][D5] |

短引文：✅「File size: Maximum 2 GB.」[D2][D2]；✅「For containerized audio formats, both `sample_rate` and `encoding` should be omitted.」[D5][D5]

### Q2：中文模型、繁體與當前價格

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 本題優先評估的模型 | ✅ `nova-3`／`nova-3-general` 是同列的通用模型選項，支援 batch；官方將 Nova-3 列為高效能通用 ASR | [D6][D6] |
| 台灣／繁體中文 | ✅ Nova-3 語言表明列 Mandarin Traditional：`zh-TW`、`zh-Hant`；簡體另列 `zh`、`zh-CN`、`zh-Hans`，粵語繁體為 `zh-HK` | [D6][D6] |
| 何時新增 | ✅ 2026-03-31 changelog 明載 Nova-3 新增簡／繁體 Mandarin，指定 `model=nova-3` 與對應語言碼 | [D7][D7] |
| 是否輸出繁體 | ✅ 官方將 `zh-TW`／`zh-Hant` 標為繁體 Mandarin。❓ 未找到「每一字必為繁體」、台灣慣用詞或零簡體混入的保證／完整中文輸出示例；本次未測字體純度 | [D6][D6]、[D7][D7] |
| 還必須用 Nova-2 嗎 | ✅ Nova-2 仍列有繁體中文，但 Nova-3 現在也已支援；官方把 Nova-2 定位為 Nova-3 尚未支援語言等用途。不能再因「Nova-3 不支援中文」而強制選 Nova-2 | [D6][D6] |
| 預錄 PAYG 價格 | ✅ Nova-3 Monolingual **$0.0043／分鐘**；Multilingual **$0.0052／分鐘**。本題 `language=zh-TW` 使用單語模型的文件選項，不套 streaming 促銷價 | [D8][D8]、[D6][D6] |
| keyterm 與加購 | ✅ 預錄 keyterm **另加 $0.0013／分鐘**；Redaction +$0.0020、Entity Detection +$0.0017；Smart Formatting 與預錄 Speaker Diarization 為 Included | [D8][D8] |
| 詞彙加購合計 | ✅ 0.0043＋0.0013＝**$0.0056／分鐘（換算）**，僅為上述公開單語基價＋keyterm；❓ 不能當成已確認含 MIP opt-out 差額、稅費或專案合約的最終價格 | [D8][D8]、[D1][D1] |

短引文：✅「Chinese (Mandarin, Traditional): `zh-TW`, `zh-Hant`」[D7][D7]

現行模型範圍（文件列表，不是已登入帳號的可用模型列舉）：

| 家族 | 文件列出的 ID／適用範圍 | 官方來源 |
|---|---|---|
| Nova-3 | ✅ `nova-3`、`nova-3-general`、`nova-3-medical`、`nova-3-pharma`。後兩者的語言不可套用一般 Nova-3 中文清單 | [D6][D6] |
| Nova-2 | ✅ `nova-2`、`nova-2-general`；另有 `nova-2-meeting`、`nova-2-phonecall`、`nova-2-finance`、`nova-2-conversationalai`、`nova-2-voicemail`、`nova-2-video`、`nova-2-medical`、`nova-2-drivethru`、`nova-2-automotive`、`nova-2-atc`，具名專用選項在表中為英文 | [D6][D6] |
| Legacy／Whisper | ✅ 仍列 Nova、Enhanced、Base 家族；Whisper 為 `whisper-tiny`、`whisper-base`、`whisper-small`、`whisper-medium`／`whisper`、`whisper-large`。此列非所有 legacy variant 的完整展開 | [D6][D6] |
| Flux | ✅ `flux-general-en`、`flux-general-multi` 定位為 streaming／voice agent；❓ 未找到可當作本題 `/v1/listen` 預錄模型的證據，不將 Flux 列入 batch 選單 | [D6][D6]、[D9][D9] |

### Q3：language=multi 與中英混說

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| Nova-3 multi 精確語言清單 | ✅ 英文 `en`、西班牙文 `es`、法文 `fr`、德文 `de`、印地文 `hi`、俄文 `ru`、葡萄牙文 `pt`、日文 `ja`、義大利文 `it`、荷蘭文 `nl`；**不含中文** | [D6][D6]、[D9][D9] |
| Nova-2 multi | ✅ 只列 Spanish＋English；不是中文 multi 替代方案 | [D6][D6] |
| zh-TW 裡的英文 | ✅ 官方語言頁說：指定單一 language 時只嘗試轉錄該語言，其他語言的 speech 不轉錄。❓ 沒有找到專門說明華語中的英文借詞、品牌或技術名詞會如何處理的例外／品質保證；不能斷言每個英文詞一定消失或一定正確保留 | [D10][D10] |

短引文：✅「Speech in other, non-specified languages will not be transcribed.」[D10][D10]

**文件綜合的實作判斷：**以 `nova-3&language=zh-TW` 作為中文試驗起點；不要為了中英混說改成不含中文的 `multi`。❓ 中英混說仍缺本次官方配對保證，需另外的真人語料驗收；這不是本次已完成的工作。[D6][D6]、[D9][D9]、[D10][D10]

### Q4：Keyterm prompting 與舊 keywords

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 參數／序列化 | ✅ query 用單數 `keyterm`；多項重複：`keyterm=term1&keyterm=term2`。片語空白用 `%20` 或 `+`，不是逗號／分號／換行清單，也不是 JSON body | [D11][D11] |
| 權重 | ✅ plain terms，不支援 `:INTENSIFIER`；錯誤寫法可能被當成單一 literal term，沒有報錯也不表示偏置生效 | [D11][D11] |
| 限額 | ✅ 頁面概述寫 up to 100 項；硬性限制段落寫每請求全部 keyterm **合計 500 tokens**，建議重要的 20–50 項。❓ 未找到明確說明「100 項」是否另外有獨立拒絕規則，以及中文 tokenizer／token 計算 API；不能把中文字數當 tokens | [D11][D11] |
| 模型／語言 | ✅ 預錄支援 Nova-3 單語及多語；Flux 的支援屬 streaming。預錄 feature matrix 將 Keyterm 列為 **All available** 語言，Nova-3 語言表含繁體中文 | [D11][D11]、[D12][D12]、[D6][D6] |
| 中文能否用 | ✅ 按官方 feature matrix 的 All available 與 Nova-3 繁中列表，文件涵蓋中文 keyterm；❓ keyterm 專頁未列中文獨立示例／品質數值，本次沒有中文偏置實測 | [D12][D12]、[D6][D6]、[D11][D11] |
| 舊 keywords | ✅ 仍供 Nova-2／Nova-1／Enhanced／Base 使用；**Nova-3 不支援 `keywords`，改用 `keyterm`**。舊制上限 100 keywords，語法可有 `keywords=WORD:INTENSIFIER` | [D13][D13]、[D1][D1] |

短引文：✅「Key Terms are limited to 500 tokens per request.」[D11][D11]

### Q5：格式、filler words 與聽寫建議

| 參數／問題 | 查證結果 | 官方來源 |
|---|---|---|
| smart_format | ✅ boolean，預設 false；所有可用語言，實際 formatter 隨模型與語言改變；開啟便包含 punctuate，無須再送 `punctuate=true`。英文有最完整的日期、金額、網址等格式化能力，不全套保證中文 | [D14][D14] |
| punctuate | ✅ boolean，預設 false；所有可用語言，加標點與大小寫 | [D15][D15] |
| filler_words | ✅ boolean，預設 false；文件限定 **English**。false／省略時移除的是最常見的 `uh`、`um`，不是所有口語贅詞。專頁列 Nova／Nova-2／Nova-3 general，不能只因模型總覽偏向推薦 Nova-2 就說 Nova-3 一概不支援 | [D16][D16]、[D12][D12] |
| numerals | ✅ boolean，預設 false，特定語言限定。清單有粵語繁體 `zh-HK`，**沒有 Mandarin `zh-TW`／`zh-Hant`**；❓ 不把粵語數字轉寫支援套給台灣華語 | [D17][D17] |
| 中文 disfluencies | ❓ 已讀格式化與 filler 文件沒有承諾移除中文「嗯、那個、就是」、重複、結巴或改口；`filler_words=false` 不能當中文 CLEAN 模式 | [D16][D16]、[D12][D12] |

短引文：✅「the two most common fillers, “uh” and “um”, are stripped out」[D16][D16]

**工程建議（依文件選擇，非 Deepgram 特定中文最佳設定承諾）：**起始用 `model=nova-3&language=zh-TW&smart_format=true&mip_opt_out=true`；filler_words 保留預設、numerals 不強開，不另加 punctuate。若產品只要標點、要減少其他格式轉換，可將 smart_format 改為單獨 `punctuate=true`。詞彙提示應另行顯示加購成本。[D14][D14]、[D15][D15]、[D16][D16]、[D17][D17]、[D8][D8]、[D19][D19]

### Q6：成功 JSON 與中文空白

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 文字路徑 | ✅ `results.channels[0].alternatives[0].transcript`；同一 alternative 有 confidence、words。request ID 在 `metadata.request_id` | [D1][D1] |
| smart_format 結果 | ✅ 預錄指南說 words 會包含 `punctuated_word`；不要將 `words` 陣列無條件以空白重新拼接，取代 API 已回傳的 transcript | [D2][D2] |
| 中文是否每詞加空格 | ❓ 已讀 transcript reference、中文模型／語言、格式化頁，未找到明載中文 transcript 用空白分詞或要求 strip spaces 的註記；沒有可引用的官方中文空白原文 | [D1][D1]、[D6][D6]、[D10][D10]、[D14][D14] |
| 是否應去空白 | ❓ 沒有官方依據可要求一律去除；工程上先保留 transcript，避免毀掉中英混說中的英文片語。此為保守處理建議，並非官方中文輸出契約 | [D1][D1]、[D10][D10] |

### Q7：新帳號 credits、信用卡與耗盡

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 免費額度 | ✅ PAYG 定價頁列 **Free $200 Credit**，之後按用量付費 | [D8][D8] |
| 信用卡 | ✅ 頁面明載 **No credit card required**；本次未實際註冊驗證個別帳號資格 | [D8][D8] |
| 到期 | ✅ PAYG 區明載 No expiration。✅ Terms §5.4 同時說關閉／終止帳號或訂閱等會使 credits 失效，特定方案／offer 可有更早到期。❓ 不宣稱所有促銷額度在所有情況永不失效 | [D8][D8]、[D22][D22] |
| 額度用完 | ✅ 無足夠 credits 且沒有 overage agreement，轉錄回 **402**、`ASR_PAYMENT_REQUIRED`；Terms 說初始額度耗盡須加購或加入 auto-load 才能繼續 | [D18][D18]、[D22][D22] |

短引文：✅「No minimums. No expiration.」及「No credit card required.」[D8][D8]

### Q8：錯誤 JSON、HTTP／err_code 與重試

| 情境 | 官方契約／缺口 | 官方來源 |
|---|---|---|
| 常見外形 | ✅ STT 示例的根層為 `err_code`、`err_msg`、`request_id`。不是 OpenAI 的 `error` 外層。一般錯誤也可能採 `category`／`message`／`details`，不要認為所有錯誤形狀都固定 | [D18][D18] |
| 無效 key | ✅ 401，`err_code=INVALID_AUTH` | [D18][D18] |
| 權限不足 | ✅ 一般權限不足也可能 **401**，`INSUFFICIENT_PERMISSIONS`；無權使用模型則 **403**、同一 err_code。不要只按 401 判定 key 字串錯誤 | [D18][D18] |
| credits／payment | ✅ 402，`ASR_PAYMENT_REQUIRED`；不是 429 | [D18][D18] |
| rate／concurrency | ✅ STT 429，`TOO_MANY_REQUESTS`；建議 exponential backoff | [D18][D18] |
| 壞音訊／unsupported | ✅ 400，`err_code` 是 **`Bad Request`**（含空白及大小寫），示例 err_msg 提及 corrupt or unsupported data。URL JSON Content-Type 搞錯也可能進入這類錯誤 | [D18][D18] |
| 上傳中斷／不完整 | ✅ 422，`ASR_UNPROCESSABLE_ENTITY` | [D18][D18] |
| payload 太大 | ✅ 通用處理表有 413。❓ 未找到 STT 超過 2 GB 時確切 err_code／err_msg；同頁 `PAYLOAD_TOO_LARGE`／2 MB 示例位於 **TTS 區段**，不能套到 WAV STT | [D18][D18]、[D2][D2] |
| server | ✅ 通用表列 500、502、503、504。❓ STT 每種 5xx 的確切 err_code 未找到；同頁 TTS 503 用的是 `error_code`，不能冒充 STT 範例 | [D18][D18] |
| Retry-After | ❓ 已讀 Errors／API Rate Limits 未找到 STT 保證回傳 Retry-After、值的單位或格式；不要假定每次 429 必有此 header | [D18][D18]、[D23][D23] |

短引文：✅「Invalid credentials.」[D18][D18]

**工程判斷：**保留 HTTP、原始 err_code 及 request_id；先分帳務、認證、權限與暫時限流，再決定是否重試。parser 需容忍非標準 body，不把 TTS 的錯誤字串搬進 STT 對照表。[D18][D18]

### Q9：PAYG 預錄 concurrency／rate limits

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| Nova-3 預錄 | ✅ PAYG **up to 50 concurrent requests**，北美、歐洲、澳洲、印度表皆相同 | [D23][D23] |
| scope | ✅ per project；同專案多個 keys 共用 concurrency。新增專案不增加可用總量，文件反對以分流跨專案規避限制 | [D23][D23] |
| 舊指南衝突 | ✅ Getting Started 仍寫 Nova／Base／Enhanced up to 100；現行 dedicated rate-limit 表與定價頁列 PAYG REST up to 50。❓ 不把舊概述的 100 當 Nova-3 PAYG 可用值；實際帳號仍未讀回 | [D2][D2]、[D23][D23]、[D8][D8] |
| RPM／RPD | ❓ 已讀頁未提供 Nova-3 預錄另外的固定 RPM、RPD 或每日音訊分鐘限制；並行 50 不是 50 RPM | [D23][D23] |
| 附加服務 | ✅ 同次呼叫用多種服務時採較低限制；本題純轉錄不應套 Audio Intelligence 限額 | [D23][D23] |

### Q10：MIP、保留、訓練與人工審查

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 預設訓練／保留 | ✅ Your Data 明說預設參與 MIP，STT 音訊與 transcript 留存以改進模型；Terms §3.2／3.3 說內容可用於模型訓練及逐請求退出 | [D19][D19]、[D22][D22] |
| mip_opt_out=true | ✅ query 逐請求設定；排除模型改進，音訊與逐字稿只保留到處理請求所需期間，回應後不保存內容 | [D19][D19]、[D21][D21] |
| 退出後仍留什麼 | ✅ request metadata／usage logs 可取回 90 天，summary usage 會保留超過 90 天；文件說這些 log 不包含音訊、文字或 transcript | [D19][D19] |
| 預設內容保留幾天 | ❓ 已讀頁未列預設 MIP 音訊／逐字稿固定刪除天數。Privacy §9 依業務需求／客戶協議，不可把 metadata 的 90 天套到音訊 | [D19][D19]、[D25][D25] |
| opt-out 是否改價 | ✅ API reference 提醒查看 pricing impacts；❓ 本次已讀 MIP、Your Data、定價頁未找到 opt-out 的明確加價金額／倍數或免費保證，不猜 +多少，也不宣稱不加價 | [D1][D1]、[D21][D21]、[D8][D8]、[D19][D19] |
| human review | ✅ MIP 頁提到 DataOps 整理訓練資料及受控員工存取。❓ 未找到可逐項引用的客戶音訊人工聆聽／人工標註政策、條件或「絕不人工審查」承諾；不能從 ZDR 推定處理期間無人可存取 | [D21][D21]、[D25][D25] |
| 核對退出 | ✅ Console Usage > Logs 可看 `mip_opt_out=true`，或以 Get a Project Request 查看；本次未呼叫帳號 API 核對 | [D19][D19]、[D21][D21] |

短引文：✅「Requests participate in the Model Improvement Program (MIP) by default」[D19][D19]

### Q11：註冊、API key 與無音訊驗證

| 項目 | 查證結果 | 官方來源 |
|---|---|---|
| 註冊 | ✅ 定價頁 Sign Up Free 連至 `https://console.deepgram.com/signup`；只記錄官方連結，未完成註冊 | [D8][D8] |
| key 頁入口 | ✅ `https://console.deepgram.com/`；官方流程為選 Project → Settings → API Keys → Create a New API Key。❓ 已讀頁未提供可確認通用的固定 `/api-keys` 深連結，不捏造 URL | [D26][D26] |
| 建議 key check | ✅ 官方 Authenticating 明確推薦 **`GET https://api.deepgram.com/v1/auth/token`**，`Authorization: Token <API_KEY>`；有效回傳 key 詳細 JSON，無效回 invalid credentials | [D20][D20] |
| check 所需權限 | ✅ 頁面用待測 API key 作認證。❓ 未明列此 GET 額外 minimum role／scope；不能把建 key 或 POST auth/grant 的 Member 要求套過來 | [D20][D20]、[D26][D26] |
| GET projects 替代 | ✅ `GET https://api.deepgram.com/v1/projects`、Token 認證，列出 key 關聯專案；❓ 該 endpoint reference 未明載 minimum scope，角色表本身不足以證明此端點必需哪個 scope | [D27][D27]、[D28][D28] |
| 零費用／STT 可用性 | ✅ 上述 GET 不需音訊、也不建立轉錄。❓ 已讀頁未給所有費用／quota 豁免保證；GET 成功不等於有 credits、模型權限或中文辨識品質通過 | [D20][D20]、[D27][D27]、[D18][D18] |

短引文：✅「A quick test to see if your key is validating correctly」[D20][D20]

## 2. 共用 client 的可行範圍

**文件綜合的工程結論：**Deepgram 需要獨立的請求／回應 adapter：Token API key、raw WAV body、query 參數、巢狀 transcript、根層 err_code，以及逐請求 MIP opt-out。可以共用 HTTP transport 與取消／逾時邏輯；不能把 sibling 報告中的 multipart＋Bearer＋根層 text 直接當 Deepgram 契約。這是介面設計推論，本次沒有修改 client 或執行相容性測試。[D1][D1]、[D2][D2]、[D18][D18]、[D19][D19]

## 3. 尚未得到官方答案、不可預設的項目

| 未決事項 | 本次結果與下一個證據門檻 |
|---|---|
| 中英混說／台灣口音品質 | ❓ multi 不含中文，單語文件又有語言限制；需要官方書面釐清借詞與 code-switching，以及另外授權的真人語料驗收。[D6][D6]、[D10][D10] |
| 繁體純度與中文空白 | ❓ 有繁體語言選項，沒有逐字保證或 strip-spaces 官方註記；不得先實作全空白刪除。[D6][D6]、[D1][D1] |
| 中文去贅詞／數字 | ❓ filler 只列英文、numerals 未列台灣華語，不能宣稱等同中文 CLEAN。[D16][D16]、[D17][D17] |
| opt-out 最終價格 | ❓ reference 提醒有 pricing impacts，但未找到數字，公開基價不得包裝為已確認隱私選項總價。[D1][D1]、[D8][D8]、[D21][D21] |
| 完整 WAV／帳號／錯誤驗收 | ❓ 未傳本題 WAV、未測帳號，413／5xx STT body、Retry-After、最低 GET scope 等仍有缺口。[D3][D3]、[D18][D18]、[D20][D20] |

## 4. 官方來源索引與抓取紀錄

以下各頁均於本次即時開啟。✅ 只代表頁面可讀，未知項目仍依本文 ❓；未將搜尋摘要單獨當來源。官方導向的 Console 只用來記錄入口。

| 編號 | 精確官方 URL | 本次讀取範圍 |
|---|---|---|
| D1 | <https://developers.deepgram.com/reference/speech-to-text/listen-pre-recorded> | ✅ auth、query、response、MIP pricing 提醒 |
| D2 | <https://developers.deepgram.com/docs/pre-recorded-audio> | ✅ bytes、response、2 GB／處理時間／並行概述 |
| D3 | <https://developers.deepgram.com/docs/supported-audio-formats> | ✅ 格式列表 |
| D4 | <https://developers.deepgram.com/docs/encoding> | ✅ PCM 位元規格 |
| D5 | <https://developers.deepgram.com/docs/sample-rate> | ✅ containerized 規則 |
| D6 | <https://developers.deepgram.com/docs/models-languages-overview> | ✅ model IDs／繁體／multi 語言 |
| D7 | <https://developers.deepgram.com/changelog/2026/3/31> | ✅ Nova-3 中文新增 |
| D8 | <https://deepgram.com/pricing> | ✅ 預錄價、add-ons、200 credits／免卡／並行 |
| D9 | <https://developers.deepgram.com/docs/multilingual-code-switching> | ✅ batch multi 與 Flux streaming 區別 |
| D10 | <https://developers.deepgram.com/docs/language> | ✅ 單語限制 |
| D11 | <https://developers.deepgram.com/docs/keyterm> | ✅ 格式、模型、500 tokens |
| D12 | <https://developers.deepgram.com/docs/stt-pre-recorded-feature-overview> | ✅ keyterm／formatting 語言矩陣 |
| D13 | <https://developers.deepgram.com/docs/keywords> | ✅ 舊模型／100 keywords |
| D14 | <https://developers.deepgram.com/docs/smart-format> | ✅ 格式功能與語言限制 |
| D15 | <https://developers.deepgram.com/docs/punctuation> | ✅ 預設／語言 |
| D16 | <https://developers.deepgram.com/docs/filler-words> | ✅ 英文限定及預設移除 uh／um |
| D17 | <https://developers.deepgram.com/docs/numerals> | ✅ 參數及語言清單 |
| D18 | <https://developers.deepgram.com/docs/errors> | ✅ 一般／STT／TTS 分區及 HTTP 表 |
| D19 | <https://developers.deepgram.com/trust-security/your-data> | ✅ 預設 MIP、ZDR／metadata |
| D20 | <https://developers.deepgram.com/guides/fundamentals/authenticating> | ✅ 從 `/docs/authenticating` 重導；GET auth/token |
| D21 | <https://developers.deepgram.com/docs/the-deepgram-model-improvement-partnership-program> | ✅ MIP／逐請求 opt-out |
| D22 | <https://deepgram.com/terms> | ✅ §3.2／3.3、§5.4 credits |
| D23 | <https://developers.deepgram.com/reference/api-rate-limits> | ✅ PAYG／region／scope |
| D24 | <https://developers.deepgram.com/docs/channels> | ✅ 聲道參數頁；不是完整 WAV 組合驗收 |
| D25 | <https://deepgram.com/privacy> | ✅ §9 retention 及客戶協議範圍 |
| D26 | <https://developers.deepgram.com/docs/create-additional-api-keys> | ✅ Console key 流程 |
| D27 | <https://developers.deepgram.com/reference/manage/projects/list> | ✅ GET projects |
| D28 | <https://developers.deepgram.com/guides/deep-dives/working-with-roles> | ✅ role／scope 表；未當作 GET 最小權限證據 |

抓取限制：❓ 猜測路徑 `/docs/model-improvement-program`、`/docs/api-rate-limits`、`/reference/auth/token`、`/reference/auth/token/verify` 與數個 `.md` 版本無法讀取；已改由官網實際連結找到 D21、D23、D20 等正確文件，不以失敗網址推定 API 不存在。中文空白、Retry-After、免費 credits 到期及 MIP 加價也做過限官方網域搜尋；無結果仍保留 ❓。

## 5. 交付檢查


- 已逐題覆蓋 Q1–Q11；來源使用 reference links，所有定義集中於下方，沒有第三方結論。
- 已區分 streaming／batch、處理時間／音訊時長、TTS／STT 錯誤與 metadata／音訊保留期。
- 本次僅文件研究與 Markdown 靜態讀回檢查；未做真實 API、WAV、帳號或原生 App 驗收。

[D1]: https://developers.deepgram.com/reference/speech-to-text/listen-pre-recorded
[D2]: https://developers.deepgram.com/docs/pre-recorded-audio
[D3]: https://developers.deepgram.com/docs/supported-audio-formats
[D4]: https://developers.deepgram.com/docs/encoding
[D5]: https://developers.deepgram.com/docs/sample-rate
[D6]: https://developers.deepgram.com/docs/models-languages-overview
[D7]: https://developers.deepgram.com/changelog/2026/3/31
[D8]: https://deepgram.com/pricing
[D9]: https://developers.deepgram.com/docs/multilingual-code-switching
[D10]: https://developers.deepgram.com/docs/language
[D11]: https://developers.deepgram.com/docs/keyterm
[D12]: https://developers.deepgram.com/docs/stt-pre-recorded-feature-overview
[D13]: https://developers.deepgram.com/docs/keywords
[D14]: https://developers.deepgram.com/docs/smart-format
[D15]: https://developers.deepgram.com/docs/punctuation
[D16]: https://developers.deepgram.com/docs/filler-words
[D17]: https://developers.deepgram.com/docs/numerals
[D18]: https://developers.deepgram.com/docs/errors
[D19]: https://developers.deepgram.com/trust-security/your-data
[D20]: https://developers.deepgram.com/guides/fundamentals/authenticating
[D21]: https://developers.deepgram.com/docs/the-deepgram-model-improvement-partnership-program
[D22]: https://deepgram.com/terms
[D23]: https://developers.deepgram.com/reference/api-rate-limits
[D24]: https://developers.deepgram.com/docs/channels
[D25]: https://deepgram.com/privacy
[D26]: https://developers.deepgram.com/docs/create-additional-api-keys
[D27]: https://developers.deepgram.com/reference/manage/projects/list
[D28]: https://developers.deepgram.com/guides/deep-dives/working-with-roles

