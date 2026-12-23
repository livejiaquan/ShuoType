# ShuoType 架構與原理（維護者手冊）

> 目標讀者：要改 ShuoType 程式碼的人。讀完你應該知道每一段資料流經過哪些檔案、
> 為什麼是這個設計、以及哪些地方有前人踩過的地雷。
> 產品層規格在 `docs/SPEC.md`（決策記錄 D1–D19）；本文講「程式怎麼動」。

## 0. 一句話架構

Tauri v2 桌面 app：**Rust 後端**擁有所有重活（熱鍵、錄音、STT、潤飾、貼上），
**React 前端**只是設定與統計的皮，兩者用 Tauri command/event 溝通。
本機推理（whisper.cpp、llama.cpp）使用 **in-process、Metal 加速**；語音辨識以本機 Whisper 為永遠的最後備援，使用者可依序加入 ElevenLabs／Gemini／Groq／Deepgram／OpenAI／Mistral 六家雲端服務，失敗時自動換手（設計見 `docs/STT_PROVIDER_CHAIN.md`、`docs/STT_FAILOVER.md`、`docs/STT_OPENAI_COMPAT.md`），文字整理另外設定。

**辨識路由（2026-10-01 起，2026-10-18 擴充為六家）**：`pipeline.rs::process_session` 用 `stt::plan` 依設定順序、健康狀態與本機是否就緒算出這次路線，交給 `stt/failover.rs` 依序嘗試雲端的可取消批次 HTTP，最後退本機 `SttEngine`（細節見 §4）。雲端使用固定 HTTPS 端點、記憶體 PCM、逐家金鑰（存在單一 Keychain 項目，見下方「金鑰存放」）與音訊外送同意；個人詞彙和 content-only 畫面候選另行控制。`stt_ready` 與本地 `model_present` 不混用，雲端不預載本地 STT；錄音開始的預載依同一套 `stt::plan` 算出的實際路線判斷，雲端都暫停、這次會改走本機時照樣邊錄邊載。此節取代下方歷史流程圖的「所有 ASR 都本地」假設；貼上、救援與 session 邊界繼續共用。

前端 `SpeechSettingsProvider` 持有跨頁且僅在記憶體的服務草稿，`SpeechSettings` 顯示已生效與未儲存狀態，`Vocabulary` 管理完整術語，`PermissionSetup` 共用於首次設定與一般設定。權限重試先查目前 OS 授權，`HOTKEY_WIRING` 防止背景輪詢與手動重試重複建立 listener。辨識金鑰以原生 Security framework 存取，一家一個 slot（`stt:<服務 id>`，六家都經 `stt/keystore.rs`），全部存在 `secrets.rs` 的單一 Keychain 項目（見 §9）；AI 整理選 Gemini／OpenAI 時與辨識共用同一把（SPEC D17），其他相容端點用 slot `llm:<端點 origin>`。

**2026-10-04 修改學習**：`edit_learning.rs` 由貼上前 `prepare` 擷取原生 AX 元素與 UTF-16 插入範圍，貼上成功後才 `arm`。專用 worker 保留 AX references、只讀同一欄位、穩定後抽取短詞替換；epoch 使取消／停用／清除的晚到結果失效。新錄音可保存先前已穩定的修正，但停止舊欄位讀取。兩次獨立觀察後，`Settings::vocabulary()` 合併已採用詞給 ASR；Codex 繼續只用 `manual_vocabulary()` 與既有字典。獨立 opt-in 不受畫面上下文開關代管，欄位全文不落盤。

`natural` 是另行同意的進階預覽，僅傳本次轉錄，失敗或語意保護拒絕均退回 deterministic base；尚未證明意思復原品質改善。HTTP 整理採可取消、有界回應的 reqwest 請求。`get_status`／`get_speech_config` 非同步執行；各家 `has_key` 僅查非互動的 Keychain 屬性，避免啟動時解密密鑰卡住主介面。實際密鑰僅由辨識 worker 或連線檢查的 blocking worker 讀取。

```
┌─ 使用者按住熱鍵 ─────────────────────────────────────────────────┐
│                                                                  │
│ hotkey.rs ──事件──▶ pipeline.rs dispatcher（單執行緒序列化）      │
│                        │                                         │
│                        ├─▶ state_machine.rs（純邏輯，決定動作）   │
│                        │                                         │
│                        ▼                                         │
│              audio.rs 錄音（cpal 原生取樣率 → rubato 重採 16k）   │
│                        │  放開熱鍵                                │
│                        ▼                                         │
│              context.rs 螢幕上下文（keyDown 起背景擷取；本機最多等 │
│                         250ms、雲端不等，可關）                  │
│                        ▼                                         │
│              stt/transcribe.rs 轉錄（initial_prompt = 字典+上下文詞彙）│
│                        ▼                                         │
│              textproc.rs 清理 → OpenCC 繁化 → 標點正規化 → 字典    │
│                        ▼                                         │
│ polish.rs 潤飾（RAW/CLEAN/CORRECT/ORGANIZE × local/custom/Codex providers） │
│                        ▼  （失敗一律退回原文）                     │
│              inject.rs 剪貼簿備份 → Cmd+V → 還原                  │
│                        ▼                                         │
│              history.rs 寫入 ~/.shuotype/history.jsonl               │
└──────────────────────────────────────────────────────────────────┘
```

## 1. 執行緒模型（最重要的一節）

**鐵律：熱鍵事件必須由單一 dispatcher 執行緒序列化後餵狀態機。**
keyDown/keyUp 若在不同執行緒亂序處理，錄音會卡死（prototype 實測踩過）。

| 執行緒 | 檔案 | 職責 |
|---|---|---|
| main | `lib.rs` | Tauri event loop；所有重初始化在 `setup()` 內（single-instance 檢查之後） |
| hotkey | `hotkey.rs` | 專屬執行緒持有 `HotkeyManager`（內含 `!Sync` 的 mpsc receiver），try_recv 輪詢事件＋控制命令 |
| dispatcher | `pipeline.rs::run_dispatcher` | 唯一消費熱鍵事件的地方；呼叫狀態機、觸發動作 |
| 錄音 level poller | `pipeline.rs::start_recording` | 30ms 間隔送音量給 overlay；兼錄音上限 watchdog |
| processing | `pipeline.rs::start_processing` | 每個 session 一條：上下文→STT→潤飾→貼上 |
| context capture | `pipeline.rs` 內 spawn | keyDown 後 AX 呼叫放子執行緒背景擷取（380ms 預算）；放開後本機路線最多等到 250ms deadline，雲端路線不等（`context_wait_deadline`）——上下文永遠不准卡住聽寫 |
| llm idle watcher | `llm.rs` | 每 10s 檢查內建模型閒置，5 分鐘未用即卸載 |
| stt idle watcher | `pipeline.rs::spawn_stt_idle_watcher` | 同款政策卸載 whisper（large-v3-turbo 常駐 1.6GB 是待機大頭）；只在狀態機 IDLE＋engine `try_lock` 成功才動手；回載走「錄音開始即背景預載」（1.4s 載入被說話時間蓋掉）＋`process_session` 同步補載保底；門檻可用 `SHUOTYPE_STT_IDLE_SECS` 覆寫（驗證用） |
| accessibility poller | `lib.rs::init_core` | 未授權時每 2s 輪詢，授權後自動啟用熱鍵 |

跨執行緒溝通一律 `crossbeam_channel`；共享狀態一律 `Mutex`（`Core` 結構）。

`audio_recovery.rs` 保存最近一筆雲端失敗音訊，固定 120 秒期限，由單一 worker 清除；`retry_audio_recovery` 重算目前路線，且必須與使用者確認的服務相同才用 `stt::retry` 重送（不改送別家），結果放入 pending queue，不經 LLM 或貼上。新 session、服務設定、上下文開關或手動清除會取消並使晚到結果失效。入口有兩個：膠囊失敗卡片的「重試」（見 §8），以及前端 `AudioRecovery` 的倒數、費用確認及清除動作。

## 2. 狀態機（`state_machine.rs`）

純邏輯、無 IO、可完整單元測試。狀態：

```
IDLE ──keyDown──▶ HOLD ──放開<0.35s──▶ HANDSFREE（免持）
                   │                        │
                   └─放開≥0.35s─┐           └─keyDown─┐
                                ▼                     ▼
                            PROCESSING ◀──────────────┘
                                │ 完成（session 序號吻合才作數）
                                ▼
                              IDLE
```

- **session 序號**：每次進 PROCESSING 遞增；完成回報帶序號，過期結果直接作廢。
  這防止「上一句還在轉錄、使用者又講了一句」的結果錯位。
- **Esc 語意**：錄音中＝取消並丟棄音訊（`cancel_recording`：不轉錄、不保存錄音、不進 history）；處理中＝停止後續動作，已產生的結果只進 history 不貼上。辨識階段的取消會中止雲端請求與本機解碼（`SttEngine::transcribe_cancellable`：每次辨識裝新的 transcribe.cpp `CancelToken`，監看執行緒每 20ms 看本次取消旗標與 `SHUTTING_DOWN`），放掉引擎鎖，下一段聽寫、換模型與結束 App 不必等舊解碼跑完。
- **一般聽寫在 Cmd+V 送出的同一把 sm 鎖內就回 IDLE**：剪貼簿還原（等目標 App 讀取約 300ms）與寫歷史留在處理執行緒背景完成，期間按熱鍵直接開始下一段錄音，不會被當成處理中吞掉；Esc 也已解除攔截，這段時間按 Esc 會送到目標 App；下一次貼上仍由剪貼簿交易鎖排在這次還原之後。這段期間「貼上上一筆」「換回原文」照處理中處理（`Core::delivery_in_flight`），較晚記住的舊交付不會蓋掉較新的（`remember_delivery_unless_superseded`）。翻譯／改寫的收尾仍核對處理中狀態，但只限還沒貼出時：Cmd+V 已送出（或已替換選取）後，等剪貼簿還原期間按的 Esc 或開始的下一段，不會把已貼出的結果記成取消，照常寫歷史、記交付；還沒貼出就取消，比照一般聽寫寫一筆 `cancelled` 歷史（含資料收據），不貼上、不放待取。
- **⌃⌘V／⌃⌘Z 不佔 dispatcher**：閒置檢查在 dispatcher 上做，交付本身（等剪貼簿、Cmd+V、驗證替換，最多約一秒）交給單一 `delivery-shortcuts` 執行緒依序執行；期間按聽寫鍵立刻開始錄音。結果膠囊只在仍閒置且同一場次時顯示（不蓋掉新錄音），主視窗 toast 照送。
- Esc 攔截是**條件式**的：只在非 IDLE 時註冊全域 Esc（`hotkey.rs Ctl::ArmEsc/DisarmEsc`），
  IDLE 時完全放行，不干擾系統。
- 移植時必須逐案通過 `prototype/tests/test_state_machine.py` 的對應案例（已對齊）。

## 3. 音訊（`audio.rs`）

- cpal 用**裝置原生取樣率**擷取（不強迫硬體改率——某些裝置會拒絕），
  rubato `FftFixedIn` 重採樣到 16kHz mono f32（whisper 的輸入格式）。
- RMS 平滑：`level = level*0.6 + rms*0.4`，餵 overlay 波形。
- 防呆：錄音 <0.3s 或 RMS <0.01（靜音）直接標 error/silent，不進轉錄。
- 錄音上限 540 秒（9 分鐘，`MAX_RECORDING_S`），最後 60 秒膠囊顯示倒數；由 level poller 兼任 watchdog 送 `ForceStop`。

## 4. STT（`stt/`）

- 抽象：`SttEngine` trait（`id/load/unload/transcribe`）＋ `SttRequest`（audio/language/initial_prompt）。
- 實作：`stt/transcribe.rs` 的 `TranscribeEngine` 走 `transcribe-cpp`（whisper.cpp 家族，Metal），Whisper 與 Qwen3-ASR 共用。
- 模型目錄：`registry.rs` 宣告式清單（id/label/url/size/recommended），
  檔案放 `~/Library/Application Support/ShuoType/models/`。加模型＝加一行。
- `condition_on_prev_tokens: false`：降低幻覺循環（prototype 實測）。
- **initial_prompt 是準確度關鍵**：`build_initial_prompt(terms)` 只產生
  `X、Y。` 形式的正規詞彙清單，不把 prompt 寫成指令句；以保守 180-token
  預算從前端截斷，保留排序在尾端的高價值詞。
  terms = 使用者詞彙表／個人字典正確詞 ＋ 螢幕上下文抽出的英文、技術與 CJK 詞。
  這讓 Whisper 在解碼階段就偏向正確拼法，而不是事後修。
- **雲端服務**：`stt/provider.rs` 是服務能力表（`ProviderId`：名稱、模型、網域、詞彙偏置、是否需金鑰與同意）；
  Groq／OpenAI／Mistral 共用 `stt/openai_compat.rs`，ElevenLabs、Gemini、Deepgram 各有自己的模組，
  都走 `stt/http.rs` 的可取消送出。
- **預先連線**：`stt/warm.rs` 在送出音訊或文字之前先把 HTTPS 連線建好（不帶金鑰與內容的 `HEAD /`），
  真正的請求從同一個連線池沿用，省掉 DNS＋TCP＋TLS。對象只有這次聽寫會送資料過去的服務：
  第一家辨識服務（`stt::plan` 的第一個候選）與整理端點（`polish::warm_target`，放行條件與送出前相同）。
  閒置連線留得住的服務（ElevenLabs、Groq、Gemini，實測 55 秒仍可沿用）開始錄音就連、每 20 秒補一次；
  Deepgram 約 5 秒就關閉閒置連線，和整理端點、沒量過的服務一樣改在放開熱鍵時連。失敗一律忽略。
  量測工具：`cargo run --example perf_warm -- <cold|warm> <服務>`。
- **換手**：`stt/failover.rs` 執行器不認識任何服務，只看 `stt/failure.rs` 的失敗型別；各服務模組自己
  把錯誤格式分類成該型別，`stt/health.rs` 記憶體內暫停額度用完或故障的服務。`stt_provider` 仍是使用者
  排的第一家，實際路線由 `stt::effective_route` 計算。

## 5. 螢幕上下文（`context.rs`）

macOS Accessibility API 抓：前景 app 名稱、視窗標題、焦點元件游標前後文（±500 字）、
選取文字（200 字）、視窗可見文字 BFS（3000 字/800 節點，只收
StaticText/TextField/TextArea/Heading 內容性角色）。

**踩過的坑與防護（改這個檔前必讀）：**
- system-wide AX 元素查 `AXFocusedApplication` 會回 -25204（CannotComplete）——
  **必須走 NSWorkspace 拿前景 pid** 再 `AXUIElementCreateApplication`。
- AX 呼叫可能卡住：一般 Context capture 有 380ms 整批預算；Context 目標指紋只讀
  metadata，單次 AX timeout 40ms、整批 240ms。Context 在 keyDown 後背景擷取，
  放開後 pipeline 最多再等到 250ms deadline；逾時只停用該次 Context。貼上交付
  不再要求 AX metadata，只在 Cmd+V 前確認目前有外部前景 App。
- CF 記憶體：AX 回傳都是 create rule（+1 retain），用 `Owned` RAII 包，drop 時 CFRelease。
  CFArray 的元素歸陣列持有，要留用必須自己 CFRetain。
- **隱私鐵律**：焦點元件 role/subrole 是 `AXSecureTextField` 整塊跳過；
  BFS 收文字前也檢查 subrole（未聚焦的密碼欄可能 role 是普通 TextField）。
  上下文只存在記憶體、傳給潤飾後即丟，永不落盤、永不進 history。
- 大文件防護：讀字串屬性前先 `CFStringGetLength`，超過 20 萬字放棄，不做整串複製。

## 6. 潤飾層（`polish.rs` ＋ `llm.rs` ＋ `swift/apple_intelligence.swift`）

`Polisher` enum，`from_settings()` 依 config 建構：

| provider | 路徑 | 原理 |
|---|---|---|
| `apple` | Swift bridge 靜態連結 | macOS 26 FoundationModels 系統端上模型（~3B），零下載、不占本程序記憶體 |
| `builtin` | `llm.rs`（llama-cpp-2） | in-process llama.cpp，GGUF 模型（Qwen3-4B 推薦），Metal 全層 offload |
| `ollama`/`lmstudio` | HTTP | OpenAI-compatible chat/completions（localhost:11434 / :1234） |
| `custom` | HTTP | 任意 OpenAI-compatible 端點，API key 存 macOS Keychain（`secrets.rs` 單一項目，slot `llm:<origin>`），不進 JSON |
| `codex` | `codex.rs` 子程序 | 使用既有 Codex CLI auth 的 ephemeral `codex exec`；空 cwd、無工具、stdin、structured output。CLI 在本機，但推理永遠屬 cloud |
| `off` | — | 出廠預設。**不悄悄外連是產品鐵律** |

**輸出模式（與 provider 正交，2026-07-12 P0 Meaning Lock 定案）**：

| mode | 允許的改動 | guard |
|---|---|---|
| `raw` | 無——完全逐字（也是所有失敗的安全退回） | — |
| `clean`（選用） | 刪停頓邊界純填充詞、明確改口只留最終版、補不改語氣的標點；**LLM 不得修改任何文字／英數 token**——專有詞修正交給 STT Context 偏置＋個人字典 | 錨點 multiset（數字/否定/日期/術語）＋語意字元序列比對（窄容忍：前一字元是空白且非句首的「那個/就是說」可缺席——STT 不替停頓補標點，中英間距後的填充詞實測會卡）＋相似度/新增內容比例 |
| `correct`（首次啟用需明確同意） | 最多三個英文專業詞拼法正規化。target-only whitespace merge 已因 `A PI→API`、`The Rapist→TheRapist` 反例全面關閉；空白合併與已知 source→target 一律走個人字典。目前 Codex 只保留尾端兩字母單連字號的極窄實驗 heuristic（如 `Clau-de→Claude`），並明示它只是降低風險、不是語意證明。不允許純改大小寫、猜測字母替換、新增分詞，也不改數字、日期、否定、URL、email、path、版本或帶數字 token | Codex structured edits 逐項驗證；replacement 必須命中使用者詞彙／正確拼法清單，或另行同意且 guard 可採用的 canonical Context term。source 必須是恰一個連字號、左側至少四字母、右側恰兩字母，移除後逐字等於 target；proposal text 必須逐位元等於本機 deterministic 套用結果。`A PI→API`、`The Rapist→TheRapist`、`Under-score→Underscore`、`re-sign→resign`、字母不同、同音誤認、普通詞分合與含數字固定格式只走使用者明確建立的個人字典 |
| `organize`（首次啟用需明確同意） | 完整句讀重排、分段、明確列舉格式化、完全重複合併 | 事實錨點＋內容覆蓋比對 |

設定 schema 讓 mode／provider 保持正交，runtime 則使用 fail-closed capability
matrix：`correct` 目前只配 `codex`；`codex` 除 `raw` 外只配 `correct`。離開 Codex
時若仍在 CORRECT，`set_llm_config` 同一交易改回 CLEAN；所有 mode/provider
commands 與 pipeline 入口都重驗相容性，避免 stale UI 或競態繞過。前端停用卡片
僅是 UX，不是安全邊界。

**合約（不可違背）**：`transform()` 是 pipeline 唯一入口，任何失敗（provider 掛掉、
guard 拒絕、取消）一律回 deterministic base text（個人字典後的原文），並在 history
留下 requested/effective mode、provider、fallback 原因——UI 可顯示 raw/final 與
復原依據。Codex 紀錄另含可選 `codex_payload_started` 布林值；只有主
`codex exec` stdin 已寫入至少一個 payload byte 才為 true，runtime/version/login
預檢不算。UI 因此能區分「未傳送／未用模型額度」與「傳送已開始但未必完成」，
且不記錄 request 內容。聽寫不可因 LLM 掛掉而失敗。CLEAN 不把螢幕文字送給 LLM（lexical
contract 封閉）；CORRECT 預設只送轉錄，以及與本次轉錄相關且 correction guard 可採用的正確拼法與使用者明確建立的個人 canonical
terms，另行同意時也只加上 guard 可採用的畫面 canonical terms；三類候選共用 32 項上限，且雲端專用 extractor 只讀擷取時已分離的內容欄位，raw App 名與視窗標題不會進候選。三類候選皆空時直接回本機 unchanged，不啟動 Codex、不使用帳戶額度。只有 ORGANIZE 用 bounded Context 做可解釋的版面判斷。正確拼法清單只接受逗號／換行分隔的
ASCII canonical terms，是 stdin 中的不可信資料，不是可覆寫固定安全契約的 system prompt。
共用底層防呆沿用：空輸出、長度 > max(3×原文, 原文+200)、低重疊（離題回覆）、
變長且新增內容過半（答指令／提示詞洩漏）→ 退回。
Meaning Lock fixtures 在 `desktop/tests/eval/meaning_preservation.json`，
由單元測試直接消費——改 guard 前先跑它。

### Apple bridge 細節（`swift/apple_intelligence.swift` + `build.rs`）

- build.rs 把 Swift 檔編成 .o → libtool 打包 → 靜態連進 Rust binary；
  SDK 沒有 FoundationModels 時自動改編 stub（同名符號，回報「系統過舊」），
  外加 `-weak_framework FoundationModels` 讓 binary 在舊 macOS 能啟動。
- **必須用 `xcrun libtool`**：PATH 上可能有 GNU libtool（conda/brew）不認 `-static`。
- **用 `DynamicGenerationSchema` 不用 `@Generable` macro**：macro plugin 只隨完整
  Xcode 發佈，CommandLineTools 環境編不過；且 guided generation（強制模型只能回
  「清理後的轉錄」欄位）是抑制 3B 模型「把聽寫內容當指令回答」的關鍵——實測
  plain prompt 會生成整段程式碼或直接回答問題。
- C ABI：`shuotype_apple_ai_status()`（0=可用…4=系統過舊）＋
  `shuotype_apple_ai_polish(instructions, prompt) -> JSON 字串`（strdup 配 `shuotype_apple_ai_free`）。
  Swift 端 `Task.detached + semaphore.wait(timeout: 30s)`——逾時回錯誤，
  晚到的結果被 closure 持有的 box 安全丟棄。

### 內建 llama.cpp 細節（`llm.rs`）

- `LlamaBackend` 全程序一份（OnceLock＋初始化鎖防首次並發 double-init）。
- 模型生命週期＝Handy 實證模式：**用時載入 → 閒置 watcher（10s 巡檢，5 分鐘未用卸載）
  → 換模型先 drop 舊的再載新的**（避免雙駐留峰值）。待機 RSS 因此能回落。
- 生成：GGUF 內建 chat template → tokenize → 整批 decode → greedy 逐 token
  （糾錯任務要最保守、可重現）。
- **地雷：CJK 一個字常拆成多個 token（半個 UTF-8 序列）。生成的 token 必須
  整串收完再一次 `tokens_to_str`——逐 token 轉字串會把拆開的字靜默丟掉**
  （實測「寫的」變「的」）。
- whisper.cpp 與 llama.cpp 各自 vendor 一份 ggml，同程序共存實測無符號衝突
  （兩者都是近期上游，ABI 相容；若未來升級後出現詭異 crash，先查這裡）。

### 退出路徑（`lib.rs` RunEvent::Exit）——最常炸的地方

ggml/Metal 資源**留給 atexit teardown 會 `ggml_abort`**（SIGABRT＋crash 對話框）。
所以退出時必須主動 unload whisper 與 llama。但引擎鎖可能被背景載入/轉錄/潤飾占住：
最多重試 3 秒，還拿不到就 `libc::_exit(0)` 跳過 atexit——寧可少跑 teardown
也不給使用者 crash 對話框。signal handler（ctrlc）只准走 `AppHandle::exit(0)`，
直接 `std::process::exit` 同樣會炸。

## 7. 文字後處理（`textproc.rs`）

順序固定：`clean_transcript`（CJK 間空白清理，手刻——regex crate 沒有 lookbehind）
→ `to_traditional`（OpenCC s2twp，ferrous-opencc 純 Rust）→ `normalize_cjk_punct`
（CJK 字後的半形標點→全形，但下一字是 ASCII 英數時不動，保護 "3.14"）→ `apply_dict`。
**OpenCC 必須在 LLM 之後再過一次**——LLM 輸出可能帶簡體（pipeline 裡潤飾結果
會再走一次 to_traditional＋normalize）。

## 8. 貼上（`inject.rs`）

逐 item／type eager 備份 NSPasteboard（每個 item 至少要有一種可讀格式）→ 寫入文字與
私有 ownership marker → 等 100ms → 再驗 changeCount／marker／session／目前前景 App →
CGEvent 合成 Cmd+V → 成功時等 300ms → 只在 ownership 未改變時完整還原。
備份以 item 為安全邊界：同一 item 的冗餘 lazy flavor 若暫時不可讀，保留其餘
可 materialize 格式繼續交付；整個 item 都無法保存時才 fail closed。
備份總量預算 16 MB：超過時冗餘格式不讀，只留每個 item 的首選格式（第一個讀得到的）
與文字類格式（純文字、HTML、RTF、網址、`org.nspasteboard.*` 標記，文字先選）；
光首選格式就超過 64 MB 時不備份，照常貼上並回報 `ClipboardNotRestored`。
備份直接留住 NSData，不另複製；記錄只寫 item／格式數量，不寫格式名稱。
貼上前重新讀取目前前景 App，因此使用者可在處理期間切到另一個輸入框；
Context 仍使用 keyDown 當下的 session-bound snapshot。交付不要求 AX 欄位 identifier
或 title；沒有外部前景 App 時不送 Cmd+V，結果進 pending recovery queue。
富文字、圖片與檔案格式在預算內都保留；使用者在期間 Copy 的新內容不會被 ShuoType 覆蓋。

### 膠囊提示卡片協定（`overlay_client.rs` ＋ `pipeline.rs` ＋ `prototype/mic_indicator.swift`）

沒貼上、辨識失敗與其他錯誤、麥克風問題都走膠囊上的提示卡片，不開復原視窗、不喚回主視窗
（行為見 `docs/SPEC.md` 開頭 2026-10-24 更新）。`feedback.rs::needs_recovery_window` 只對規則表
沒列的未知 outcome 回 true。

**Rust → Swift**（`~/.shuotype/indicator.sock` 的單行文字命令）：

```
card <id> <error|info> <秒數> <icon>␟<標題>␟<說明>␟<按鈕>␟<按下後文字>␟<行數>
card-clear [id]
```

- `overlay_client.rs::card()` 組這一行：前三欄以空白分隔，後面六欄以 U+001F（上面的 ␟）分隔，
  因為說明文字本身有空白。組之前把換行與 U+001F 換成空白並截長度（icon 40、標題 60、說明 300、
  按鈕 24 字、按下後文字 20 字），行數限 1–2。`<icon>` 是 SF Symbols 名稱。
- 按鈕欄留空＝只有 ×。按下後文字留空＝按下就收起（重試）；有值＝按鈕改成該文字、卡片留著（複製→已複製）。
- `card-clear <id>` 只收起 id 相符的那張（id 不符代表已是更新的一張），不帶 id 收起任何一張。
- Swift 的 `showCard` 進入 `.card` 狀態並設逾時，`clearCard` 負責收起。只有游標在膠囊本體上才接收
  點擊，其餘穿透給底下的 App。

**錄音與處理中的附加命令**（舊版 Swift 不認得就忽略，聽寫照常）：

| 命令 | 何時送 | Swift 怎麼畫 |
|---|---|---|
| `recording [session]` | 開始錄音 | 原本的波形；session 用在免持 ✕／✓ 按鈕回報 |
| `mode <標籤>` | 翻譯／改寫開始錄音，緊接在 `recording` 之後 | 波形左側一小段字：翻譯「→ 英文」（依當次 `target_language`，名稱同 `languages.ts`，由 `settings::target_language_name` 對照）、改寫「改寫」。聽寫不送。免持時保留，進入處理或任何其他狀態就清掉 |

| `processing` | 放開快捷鍵，開始處理 | 原本的三點動畫；記下處理開始時間 |
| `processing-stage <文字>` | 階段一開始就送：送出辨識前「辨識中…」；真的啟用 AI 整理（有效模式不是 RAW）時「整理中…」；翻譯／改寫的第二段「翻譯中…」「改寫中…」 | 只記下來。處理滿 3 秒（`IndicatorFeedback.stageDelay`）才在三點右側畫出，短句不出現任何字；`processing-wait`（「ShuoType 仍在處理你上次的轉錄」）期間不畫，等待提示結束再回到階段字 |

`mode` 沒有併進 `recording <label>`：`recording` 唯一的參數已經是 session。
3 秒門檻放在 Swift：Rust 不必另開計時執行緒，畫面時間也以膠囊實際進入處理狀態為準。

**Swift → Rust**（同一條 socket）：`button action <id>`（主要按鈕）、`button dismiss <id>`（× 或逾時）。
由 `OverlayButton::parse` 解析、`pipeline.rs::handle_card_button` 處理。Swift 只畫卡片與回報，
動作都在 Rust 執行——例如卡片上只有截短的一行，複製時由 Rust 依 recovery id 取完整文字寫入剪貼簿。

選單列也走這條連線：`button paste-last` 與 ⌃⌘V 共用 `paste_last`；`button open-page history|settings`
切主視窗頁面。App 已在執行時 macOS 不會把 `openApplication` 的參數傳進去，`--history`／`--settings`
只在冷啟動或 single-instance 轉發時有效，所以 Rust 在 `init_core` 就先連上 sidecar，不等第一次聽寫。
選單列的「今日 N 次・M 字」與最近 5 筆不走 socket，由 Swift 直接讀 `history.jsonl`，今日統計的算法同
`history.rs::summarize_usage`（主視窗活動日曆）。Swift 從檔尾往回讀，讀到比今天早的紀錄就停，所以 Rust
改寫歷史（`update_delivery`、保留期限清理）時要維持行序＝時間順序。

**同時只有一張卡片**：`Core.card: Mutex<Option<(u64, CardAction)>>`。`show_card` 用新 id 覆蓋，
`take_card` 只認目前這張的 id，舊卡片晚到的點擊不動作。

| `CardAction` | 按鈕 | 何時出現 | 逾時 |
|---|---|---|---|
| `CopyPending(recovery_id)` | 複製→已複製 | `paste_failed`／`focus_changed`；重試成功 | 999 秒 |
| `RetryAudio { audio_id, provider }` | 重試 | `stt_failed`／`error`，記憶體音訊還在 | 音訊剩餘秒數 |
| `OpenSpeechSettings(notice)` | 打開設定 | 失敗類型是金鑰、權限或額度 | 24 小時 |
| `OpenMicrophonePrivacy` | 打開系統設定 | 沒有麥克風權限 | 9999 秒 |
| `UseMicrophoneOnce(name)` | 下一次改用 name | `silent`，且這次是排名裡具名的麥克風（非 auto、非覆寫）、排除它後自動規則還挑得到別支 | 20 秒 |
| `Dismiss` | 只有 × | 音訊已不在，或麥克風裝置不可用 | 10 秒 |

收起：× 或逾時只收起，`CopyPending` 同時移出待取佇列（文字仍在歷史紀錄）；⌃⌘V 貼出同一則時
Rust 送 `card-clear <id>`；開始新錄音時 `start_recording_armed` 清空 `Core.card` 與待取佇列，
膠囊的錄音狀態直接蓋掉卡片；儲存金鑰或連線測試成功時，`clear_speech_settings_card` 收起
`OpenSpeechSettings` 卡片。
卡片還在時，Swift 略過 `hint`（打字提醒、模型切換中按 ⌃⌘V 的「聽寫結束後再試一次」）和 `notice`
（例如 ⌃⌘V 的「已貼上上一筆」），不蓋掉卡片：被蓋掉的卡片不會回報 dismiss，`Core.card` 和膠囊重啟時
的重送都還記著它，使用者卻看不到按鈕。要先收起卡片再提示的地方，Rust 先送 `card-clear`。
例外是按鈕已經按過、只剩「已複製」的卡片：`take_card` 已經拿走它（複製成功不再送 `card-clear`），
提示照舊蓋掉。
`UseMicrophoneOnce` 按下只設記憶體內的 `Core.mic_override`：下一次 `start_recording_armed` 取走並套用
（`microphone_ranking::with_override`），使用者經 `update_microphone_ranking` 改排名時清掉；自動記成已見過
走 `record_seen_microphones`，不清。

## 9. 設定與資料（`settings.rs`、`history.rs`）

- `~/.shuotype/config.json`：扁平 schema（與凍結的 Python prototype 相容，未知鍵保留）。檔案 0600、目錄 0700。
  只有 Rust 讀寫；Swift 膠囊／選單列（`prototype/mic_indicator.swift`）不讀也不寫設定：麥克風子選單的狀態經 socket
  由 Rust 送（`mic-status`），改選項回 `button mic …`／`button mic-refresh` 由 Rust 寫設定。
  Swift 只讀 `history.jsonl`（最近聽寫與今日統計，用到 `ts`、`status`、`text` 欄位），
  改這幾個欄位時要同步 Swift。
- 多鍵更新用 `update_config_keys`（單次讀寫）——分次寫會在連續操作時留下混搭中間態。
- **連線測試（2026-11-11 起，`stt/check.rs`）**：對各家**辨識端點**送不含音訊的請求（OpenAI 相容三家 `POST /audio/transcriptions` 不附 file、ElevenLabs `POST /v1/speech-to-text` 只帶 model_id、Deepgram `POST /v1/listen` 空本文），金鑰無效回 401、缺辨識權限回 401／403、都通過才會因缺音訊回 400／422；不送音訊、不計費。不用 `GET /models`：OpenAI（`api.model.read` vs `api.model.request`）與 ElevenLabs（逐端點限制）的受限金鑰把列模型和辨識分成不同權限。Gemini 例外：金鑰無效也回 400，改用 `models.list` 並讀 `error.details[].reason`（`API_KEY_INVALID`、`API_KEY_SERVICE_BLOCKED`、`SERVICE_DISABLED`）。判讀是純函式 `interpret`，測試用各家實際回應。**2026-11-29 起結果分兩層**：`Verified::Transcription`（回應明確是缺音訊、或 Gemini 查得到選定模型）才解除該家的「需要處理」並收起**該家**的錯誤卡片；`Verified::KeyOnly`（服務忙碌、或 400／422 看不出是缺音訊）只解除「金鑰無效」。Gemini 改查 `models/{選定模型}`。OpenAI 401（無效金鑰／缺辨識權限／IP 限制）與 Mistral 402（點數、花費上限、付款失敗）、模型無效的判讀與聽寫共用 `openai_compat` 的同一套函式；`cargo test --lib -- --ignored live_fake_key` 用假金鑰實打六家確認請求組法。
- API key 永不進 JSON。**金鑰存放（2026-11-05 起，`secrets.rs`）**：所有服務共用一個 Keychain 項目（service `ShuoType`、account `api-keys`），明文是 `{slot: key}` 的 JSON，slot 為 `stt:<服務 id>` 或 `llm:<端點 origin>`；項目的 comment 屬性只存 slot 名稱清單，`has_key` 只讀屬性、不解密。原因：自簽憑證沒有 Team ID，登入鑰匙圈的 partition list 只能記每次建置的 cdhash，每次更新每個項目都要使用者輸入一次登入密碼；合併後一次更新只問一次（改 Developer ID 簽章後才會完全不問）。舊版一家一個項目（`Claro ASR <服務>`、`Claro LLM`）在該 slot 第一次被讀取時搬進來並刪除；讀取失敗（例如使用者拒絕授權）不當成空的，以免下次寫入蓋掉其他服務的金鑰。測試與非 macOS 走記憶體假鑰匙圈。
- `history.jsonl`：append-only，每筆含 raw/text/status/duration/timings。
  上下文**永不**寫進去。

## 10. 前端（`desktop/src/`）

- `App.tsx`：側欄殼＋每 2s 輪詢 `get_status`＋事件監聽（模型下載進度、麥克風電平、聽寫處理／終態）。沒貼上、辨識失敗與其他錯誤、麥克風問題由膠囊卡片處理（見 §8），主視窗不喚回、不重複顯示；其餘未完成終態（太短、靜音、空結果、翻譯／改寫失敗）才在主視窗顯示回饋條。
- 頁面：`Home`（統計卡＋未就緒 banner）、`History`、`Dictionary`、`Onboarding`（首次設定）；`Settings`（所有設定列）放在 `SettingsModal` 設定彈窗裡；`Recovery` 是復原視窗（`#recovery`）。
- `downloadState.ts` 合併事件與後端模型清單：準備、下載、取消中、已取消、
  失敗可續傳與完成都有單一狀態；終態優先於可能過期的 `downloading=true`。
- **視窗拖曳（連踩兩坑，真機實測才暴露）**：`-webkit-app-region` 是 Electron 的，
  在 Tauri 完全無效；改用 `data-tauri-drag-region` 後仍拖不動，因為
  (1) **`core:window:default` 權限集只含唯讀 getter，不含 `allow-start-dragging`**，
  拖曳 IPC 被默默拒絕——capabilities 必須明確加 `core:window:allow-start-dragging`；
  (2) Tauri 內建的 drag-region script 只認 `event.target`「本身」有該屬性，
  子元素（logo、標題文字）全不觸發。因此 `App.tsx` 自己監聽 mousedown 用
  `closest('[data-tauri-drag-region]')` 判定並呼叫 `startDragging()`，
  互動元件（button/input/.no-drag）排除；屬性本身保留當標記。
- 寫設定的併發原則：合併值走 ref（不吃 stale closure）、請求走 promise 佇列串行化
  （見 `pages/Settings.tsx` 的 `saveLlm`）。
- 本機服務偵測結果（Ollama/LM Studio 模型清單）綁 provider 儲存，
  渲染時比對——晚到的舊回應不能污染已切換的 provider。

## 11. 打包與權限（macOS 特有的坑）

- **驗證一律用 `npm run tauri build` 的 bundle**。`cargo build --release` 直接編出的
  binary 是 dev context，webview 會去連 devUrl（localhost:1420）→ 白屏。
  白屏除錯：`SHUOTYPE_DEVTOOLS=1` 啟動自動開 inspector（正式版需以 `npm run tauri build -- --features devtools` 編入；debug build 一律可用）。
- Swift 膠囊／menu bar（`mic_indicator`）以 **Tauri sidecar** 打進
  `Contents/MacOS/`——release runtime 不依賴 repo 路徑；`npm run build` 會先跑
  `desktop/scripts/build-indicator.sh`（需要 rustc/swiftc 在 PATH）。CI 以 bundle contract
  斷言 sidecar 存在、最低系統版本與 runtime 依賴白名單。
- 模型檔完整性：下載固定 immutable revision＋SHA-256，成功後寫
  `<模型>.shuotype-verified.json` 持久 marker；**沒 marker 的既有檔第一次 verify 要
  整檔 hash（2.5GB 秒級）**——啟動時背景預校驗補 marker，別讓聽寫路徑扛。
- `src-tauri/Info.plist` 會在打包時合併——**`NSMicrophoneUsageDescription` 必須存在**，
  否則 Finder 啟動的 app 麥克風被 TCC 靜默拒絕（連授權窗都不跳）。
  從終端機啟動會繼承終端機權限，所以「終端機測過沒事」不代表 bundle 沒事。
- 輔助使用權限跟著簽章走：**未簽章的開發版每次重建 cdhash 都變**，權限即失效，
  且**系統設定裡的舊條目看起來仍勾選、重新勾選也救不回**（TCC 綁的是舊簽章）。
  app 內建補救：啟動時跳系統授權提示＋首頁 banner（含「重設授權」按鈕，
  走 `tccutil reset Accessibility <bundle id>` 清舊條目再重新觸發詢問）＋
  每 2s 輪詢授權後自動啟用。公開下載版每一版都用同一張自簽憑證簽章，
  TCC 認的條件（bundle id＋憑證）不變，更新後不用重新授權；鑰匙圈在沒有 Team ID 時
  只能認每一版的 cdhash，所以更新後會再問一次密碼，取得 Developer ID 後才會消失。
- production WebView 使用明確 CSP，capability 只開 event listen/unlisten 與
  window dragging；遠端 provider 的 HTTP 全由 Rust 執行，不放寬 WebView 網路來源。
- 熱鍵可設定（config `hotkey`，handy-keys 字串格式），換鍵走 `Ctl::SetBindings`
  熱換註冊（主鍵與四個附加動作一起換，新鍵註冊成功才卸舊鍵），不用重啟。

## 12. 測試策略（全部無聲）

| 層 | 指令 | 蓋什麼 |
|---|---|---|
| Rust 單元 | `cargo test --lib` | 狀態機全案例、textproc、settings、polish 映射、context 詞彙抽取、hotkey preset 解析 |
| STT 管線 | `cargo run --example transcribe_file x.wav` | WAV 直進完整 STT（測試音用 `say -v Meijia -o` 無聲渲染） |
| Apple bridge | `cargo run --example apple_polish` | 真實 FoundationModels 端到端 |
| 內建 LLM | `cargo run --example builtin_polish [x.wav]` | whisper＋llama 同程序共存＋糾錯品質 |
| HTTP 潤飾 | `cargo run --example test_polish`＋mock server | 防呆三路徑（正常/空輸出/長度爆炸） |
| 上下文 | `cargo run --example show_context` | AX 擷取＋詞彙抽取（需輔助使用權限的終端機） |
| 前端 | `npm test` | Vitest/happy-dom 驗證下載狀態與 ARIA；Node test 驗證隱私安全的效能摘要 |
| UI QA | `npm run qa:prepare`＋Playwright | mock IPC 實際渲染 Home/Onboarding/Settings/History、下載取消/錯誤/續傳、最小視窗與 console |
| CI | GitHub Actions（macOS） | frontend lint/test、膠囊 sidecar 建置、Rust fmt/clippy（含 examples）/test、debug `.app` bundle contract（含前端建置） |

**驗證鐵律：絕不透過喇叭播音、絕不合成全域鍵盤事件**（會干擾正在用電腦的人）。

## 13. 怎麼加東西（常見維護任務）

- **加 whisper 模型**：`stt/registry.rs` 加一行 spec（id/url/bytes）。
- **加內建 LLM 模型**：`llm.rs::LLM_MODELS` 加一行；先驗證 GGUF URL 與 chat template。
- **加雲端 preset**：`Settings.tsx::CUSTOM_PRESETS` 加一行（base_url 必須 OpenAI-compatible）。
- **加潤飾 provider**：`polish.rs` enum 加變體＋`from_settings` 映射＋UI select 加 option；
  記得走 `guard()`、失敗退原文。
- **加設定鍵**：`settings.rs::default_config` 加預設＋accessor；前端 types.ts 同步。
  Swift 選單列不讀設定檔；它需要的值經 socket 由 Rust 送（例如 `mic-status`）。
