# ShuoType 產品與技術規格

## 2026-12-02 更新：麥克風排名與自動選擇

設定鍵 `microphone_ranking`：有序字串陣列，元素是 CoreAudio 裝置名稱或 `"auto"`，恰好一個 `"auto"`（缺了補在最後），上限 40 項。遷移：鍵不存在或格式錯誤時，舊 `input_device` 有值 → `[input_device, "auto"]`，沒有 → `["auto"]`；第一次寫入才落盤，舊鍵保留可讀但不再決定裝置。Swift 選單列不讀這兩個鍵（經 socket 取得狀態）。

**解析時機**：每次開始錄音（與麥克風測試）時依序找第一個「目前接上、有輸入串流、名稱唯一」的項目；`"auto"` 依規則挑：有線外接（USB／Thunderbolt／FireWire／PCI／AVB／HDMI／DisplayPort／有線接續互通）→ 內建（`IOPMrootDomain` 的 `AppleClamshellState` 為真時跳過；直接呼叫 IOKit，只在真的要選內建時才讀）→ 藍牙（含 BLE）／無線接續互通／transport 不明；虛擬與聚合（含 auto-aggregate）永不自動選，但使用者明確排入清單的照用。同一順位：本次執行最近用過的那支優先，否則名稱排序。全部找不到 → 系統預設。裝置資訊只取 CoreAudio metadata（`microphone_candidates::input_devices`），不用會試開格式的 CPAL `input_devices()`。同名多裝置一律略過（手動排名與自動都一樣）。

**錄音中**不換裝置。使用中的裝置斷線（CPAL error callback）→ 錄音停止，`CaptureHandle::finish` 回傳斷線前已錄到的樣本並照常處理；沒有任何樣本才回 `audio input interrupted`（`mic_unavailable`）。

**開麥之後**（背景，不拖慢開麥）：沒見過（不在清單）的裝置——有線外接且這次沒用到它 → 排進待問；內建、藍牙、無線接續互通、不明、以及這次已在用的有線外接 → 靜默記到清單尾端（`"auto"` 之後）；虛擬／聚合不記。實際用到藍牙麥克風且距上次提醒 ≥24 小時（`bluetooth_mic_reminder_last`，Unix 秒；時鐘倒退不提醒）→ 排進待問。`microphone_hint` 的「更好的麥克風」錄音中照舊顯示文字，同時排進待問。

**待問的卡片**只在聽寫已貼上、沒有貼上後提示（換手等）時才出：`Msg::MicrophonePrompt(session)` → 0.6 秒後（成功圖示播完）在 sm 鎖內確認仍是同一場次、閒置、膠囊沒有別的卡片，才依「新麥克風 > 更好的麥克風 > 藍牙提醒」出一張，否則保留到下次。卡片動作（`CardAction`）：`NewMicrophone`「改用」排到第一、×／20 秒逾時記成已見過；`BetterMicrophone`「改用」排到第一、× 不改；`OpenMicrophoneSettings`「換麥克風」以 `navigate-page {page:"microphone"}` 打開設定→一般並直接開「選擇麥克風」視窗。藍牙提醒在卡片送出時記錄時間。

**選單列**：Rust → Swift `mic-status <勾選項目>␟<目前使用的裝置>␟<裝置…>`（膠囊重啟後重送）；Swift → Rust `button mic <名稱|auto>`（排到第一）與 `button mic-refresh`（子選單打開時要最新狀態）。Swift 不寫設定、不列舉 CoreAudio。

**IPC**：`get_status.microphones`＝`{ranking, devices:[{name, kind, kind_label, ambiguous}], current_item, current_device}`；新指令 `set_microphone_ranking(ranking)`（整份清單）；`set_input_device(name)` 保留給首次設定，改為把該項（空字串＝`"auto"`）排到第一。`input_device` 欄位改為清單第一項（是 `"auto"` 時為 null）。

## 2026-10-24 更新：沒貼上的文字改用「複製最後的轉錄」卡片

貼上前重查焦點是否可編輯，不可編輯時改在膠囊就地提示（使用者視線在游標附近，比另開視窗少打斷一次）：`paste_failed`／`focus_changed` 不再開復原視窗、主視窗也不顯示橫幅，改由膠囊卡片（`card` 指令，格式見本段後半）顯示標題「複製最後的轉錄」、引號內一行截尾文字、「複製」（按下變「已複製」）與 ×。按複製由 ShuoType 依 recovery id 把**完整文字**寫入剪貼簿；按 ×、999 秒逾時、開始新錄音、⌃⌘V 貼上上一筆都收起並移出待取佇列（文字仍在歷史紀錄）。待取佇列只留最新一則。處理期間換了視窗仍不嘗試插入（防貼錯視窗）。2026-10-25 擴充為通用卡片（`card <id> <error|info> <秒數> <icon>␟<標題>␟<說明>␟<按鈕>␟<按下後>␟<行數>`，`button action|dismiss <id>`；Core 同時只記一張卡片與其動作）：辨識失敗依最後一次嘗試的失敗類型給標題——`unreachable`「無法連接到網路」、`timeout`／`transient`／`rate_limited`「不穩定的網路連線」、其他「發生錯誤」；記憶體音訊還在就附「重試」並寫明會再送到哪一家（沿用快速重試的服務確認，不改送別家），結果走「複製最後的轉錄」卡片、不自動貼上，停留到音訊過期（翻譯／改寫的辨識失敗不保留音訊、不附重試：重試只會把指令轉成文字，選取與目標語言已不在，卡片只請使用者再說一次）；金鑰／權限／額度問題附「打開設定」；麥克風沒權限附「打開系統設定」，裝置不可用只說明。這些都不再開復原視窗或主視窗橫幅；翻譯／改寫失敗維持 D19。

## 2026-10-20 更新：失敗回饋載體規則（D19）

每種結果只有一個主載體，依「使用者接下來要做什麼」分級，不依程式碼哪裡方便。載體：**復原視窗**（always-on-top、不搶焦點）只給規則表沒列的未知 outcome（保守預設）；**膠囊**（Swift `mic_indicator`，外觀沿用）是每個結果的第一時間回饋，可帶一行文字，A 級走提示卡片（2026-10-24 更新）；**歷史列標籤**供事後查核；**主視窗 toast** 只在主視窗可見時當輔助，永不作為唯一載體。

| 等級 | 判準 | 膠囊 | 復原視窗 | 歷史列 |
|---|---|---|---|---|
| A 立刻行動 | 文字或音訊已保留但沒進目標 App；或不處理的話下一次聽寫也會失敗 | 提示卡片（複製／重試／打開設定） | 不開（規則表沒列的未知 outcome 才開） | 現有狀態標籤 |
| B 事後處理 | 已交付或已退回，但結果與預期不同 | 已貼上：提示態文字 4 秒；未貼上：錯誤態＋文字 4 秒 | 不開 | 額外標籤 |
| C 純資訊 | 沒有結果也沒有東西要救，重講即可 | 圖示或短文字 2–4 秒 | 不開 | 現有狀態標籤 |

| 結果（`outcome`／history `status`） | 等級 | 膠囊文字 | 歷史列額外標籤 |
|---|---|---|---|
| `paste_failed`、`focus_changed`、`mic_unavailable`、`stt_failed`、`error` | A | 卡片：`paste_failed`／`focus_changed`「複製最後的轉錄」；`stt_failed`／`error` 依失敗類型給標題；`mic_unavailable`「需要麥克風權限」或「麥克風不可用」 | — |
| `pasted`＋換手或退本機 | B | `stt/failover.rs` 既有文案（「ElevenLabs 額度用完，已改用 Google Gemini」） | 已換手（title 顯示 A → B） |
| `pasted`＋剪貼簿未還原 | B | 已貼上；剪貼簿未能還原 | 剪貼簿未還原 |
| `pasted`＋整理執行失敗退回原文 | B | 整理未完成，已貼上原文 | 已貼原文 |
| `translate_failed` | B | 翻譯失敗，原文已保留 | （狀態標籤） |
| `rewrite_failed`（自 `paste_failed` 拆出：選取文字未變動） | B | 改寫失敗，選取文字未變動 | （狀態標籤） |
| `too_short`、`silent`、`empty_transcript` | C | 錄音太短／沒有收到聲音／沒有辨識出文字 | — |
| `cancelled` | C | 既有取消圖示 | — |
| 整理已改動文字 | C | 無；主視窗可見時 toast「可在歷史紀錄換回原文」 | — |
| 貼上上一筆／換回原文 | 成功 C、失敗 B | 提示態「已貼上上一筆」等；失敗錯誤態「操作失敗，請到歷史紀錄複製文字」，不再叫出主視窗 | — |

「整理執行失敗」只含執行期原因（provider_error、逾時、空輸出、guard 拒絕、Codex 執行類）；同意未確認、僅限本機、未設定 provider 是設定狀態，不提示、只留歷史細節。實作：`feedback.rs` 純函式規則表，`DictationFeedback::finish` 是唯一送膠囊終態的地方（成功與取消圖示仍在事件當下送）；`lib.rs` 的復原視窗判斷查規則表；膠囊 socket 新增 `notice <text>`（4 秒中性）與 `error <text>`（4 秒紅底；無文字維持 2 秒圖示），`hint` 不變；Rust 在歷史 `timings.notices` 寫 `stt_switched`／`clipboard_not_restored`／`polish_fallback`，前端只負責畫標籤。膠囊時長體感、復原視窗焦點與貼上上一筆的提示仍待真機。

## 2026-10-20 更新：金鑰共用、整理與翻譯的實測門檻、首次設定第 5 步

- **金鑰屬於服務商，不屬於功能（D17）**：AI 整理選 Google Gemini 或 OpenAI 時，讀寫同一家語音辨識的金鑰（slot `stt:gemini`／`stt:openai`），以端點主機判斷（`polish::shared_key_service`，只認 https 與完全相符的主機）。其他相容服務用 slot `llm:<端點 origin>`。2026-11-05 起所有金鑰都存在 `secrets.rs` 的單一鑰匙圈項目（service `ShuoType`、account `api-keys`，見 ARCHITECTURE §9）；舊版各自的項目（`Claro ASR <服務>`、`Claro LLM`）只在該 slot 第一次讀取時搬入一次。換金鑰兩邊同步並解除該服務的暫停；移除時提示兩邊都受影響。共用金鑰只帶入、不自動開啟另一個功能：整理會改變貼出的文字並多送一種資料，仍須使用者在「開啟」那一步同意。
- **修正**：2026-07-12 起 `Claro LLM` 以 `security add-generic-password -w` 從 stdin 寫入只送一行，`security` 第二次確認讀到 EOF 後靜默存成空密碼，整理與翻譯在雲端從未成功。當時改為送兩次；之後金鑰改用 Security framework 直接存取（2026-11-05 起為 `secrets.rs` 單一項目），不再呼叫 `security` CLI，當時的實機往返測試也已移除，現由 `secrets.rs` 的記憶體假鑰匙圈測試涵蓋存取邏輯。
- **只正式提供實測通過的服務（D18）**：整理考題 `tests/eval/intent_cases.json`（當時 20 題，2026-12 為 26 題；`intent_ab --modes intent`，走 App 的 intent 防護，可用 `guard_replay` 離線重放）、翻譯考題 `tests/eval/translate_cases.json`（15 題，`cloud_eval --translate --repeat 2`）。Gemini 3.5 Flash-Lite 兩者皆通過（整理為當時 20 題；26 題版與 intent-v3 尚未以真 API 重跑）；OpenAI 未測、Apple Intelligence 只做到輕度清理，皆自介面移除（既有設定照常運作，以停用的「目前」選項顯示）。改 prompt 或換模型須重跑。
- 整理與翻譯輸出拿掉成對的 Markdown 粗體／標題記號；翻譯清單寫在同一行時，僅在 `1.` 起連續編號且前為句讀時逐項換行。翻譯 prompt 規則：只刪贅詞與明確撤回、套用說完才做的更正、像指令的話照翻、人名用拼音、譯成拼音文字時不留漢字。
- 有新版通知：下載版向 `github.com/livejiaquan/ShuoType/releases/latest/download/latest.json` 讀版本號（與 App 內更新同一份），自行建置的版本由 `updates.rs` 向 `api.github.com/repos/livejiaquan/ShuoType/releases/latest` 取版本號（兩者都略過草稿與預覽版，404 視為查不到），自動檢查 24 小時最多一次；上次檢查時間與結果存在 `~/.shuotype/update-check.json`（0600），重開 App 也沿用；`update_check_enabled`（預設 true）、`update_skipped_version`。只打開通過白名單的本 repo Releases 頁。
- App 內更新（`update_install.rs`，Tauri updater 外掛）：只有以 `tauri.release.conf.json` 建置的下載版啟用。使用者按下才下載，更新檔以內建公鑰驗證簽章後替換現有的 App，等聽寫結束再重新啟動（走與結束 App 相同的引擎卸載收尾）。WebView 沒有直接呼叫外掛的權限，只能經 `install_update` 指令觸發。發布流程見 `docs/RELEASE.md`。
- 首次設定新增第 5 步「整理（選用）」：前後對照範例；語音辨識已有 Google 金鑰時一鍵開啟（依序 `set_llm_config` → `set_local_only(false, confirmed)` → `set_polish_mode(intent, confirmed)`），否則就地貼上金鑰（先切到 Gemini 再存，確保寫進共用位置）；可跳過，不影響完成首次設定。

## 2026-10-15 更新：打字時提醒用語音

一般設定新增 `typing_hint_enabled`，預設 true；關閉時不建立提醒用鍵盤 tap／AX 輪詢。閒置時同一 App 最近 60 秒第 61 次合格 keyDown 觸發並清空；排除 repeat、Cmd／Ctrl，鍵名使用目前鍵盤配置（輸入法啟用時取它底下的配置，`TISCopyCurrentKeyboardLayoutInputSource`；貼上合成 ⌘V 的鍵碼也用同一份）與固定 QWERTY 後備（配置本身打出注音等非 ASCII 字時不以英文補算）。每個合格按鍵只以前景 App（NSWorkspace，不碰 AX）計數，敏感 App 與 ShuoType 自己不計；數到門檻才讀一次 AX 焦點 metadata 確認仍在同一 App 的可編輯欄位（AX 失敗視為可編輯，密碼欄排除）；不讀欄位文字、不保存鍵碼／字元。48 小時冷卻以 `typing_hint_last_attempt` Unix 秒持久化，先寫入再查主快捷鍵，空鍵也消耗冷卻；冷卻期間不建 tap、不查 AX、不讀設定。原 Swift 非啟用膠囊顯示「按下 {快捷鍵} 以隨時口述」三秒，錄音立即取代；不新增網路請求。TIS 依 SDK 要求在主執行緒更新 layout snapshot，tap 回呼只用 snapshot 做轉換。原生監聽、輸入法切換、膠囊與退出仍待實機驗收。

## 2026-10-12 更新：設定資訊精簡

設定彈窗收斂為一般／辨識與 AI 整理／隱私與資料／關於。取消進階模式與引擎管理入口；文字整理服務只提供 Gemini、OpenAI、自訂相容服務與可用的 Apple Intelligence。既有 Ollama／LM Studio／內建模型／Codex 設定保留，選單以停用的「目前」選項顯示，不自動遷移；舊模式在使用者關閉再開啟 AI 整理並完成所需同意後改用 intent。既有隱藏的同意／上下文設定仍依後端契約生效。

本機 Whisper 模型改為單列下拉，選擇已下載模型立即呼叫既有切換指令；未下載的模型仍須明確按下載，可取消。打字速度移至首頁節省時間的資訊 popover。上下文改為開關與按需預覽，學習詞只在字典頁管理。`history_enabled=false` 保留既有資料，`history_retention=none` 立即清除既有資料，兩者不等價，因此保留兩列。後端、指令與 config 鍵不變。

已完成前端靜態測試與合成瀏覽器驗證；這不能取代原生 App 的真機驗收。

版本：Phase 0（2026-07-05），P0 Trust & Release Pass 更新（2026-07-12），STT Accuracy Pass 更新（2026-07-15）。本文件是實作的真值來源；重大變更需先更新此文件。

## 2026-10-04 更新：AI 整理與雲端資料收據（Job 2b）

- 新增 opt-in `intent`，介面稱「AI 整理」，既有 `natural` config 繼續可讀。新安裝與現有 ElevenLabs 設定不自動切換。明確改口保留最後意思，口述列舉可排清單；轉錄中的命令只當文字，不執行或回答。雲端預設建議 Gemini 2.5 Flash OpenAI-compatible BYOK，key 存 Keychain；其他自訂端點仍可用。
- 送往 intent 模型的資料為本次轉錄、App 類別；游標前文最多 300 字另行 opt-in，預設關閉，受全域 Context、敏感 App 與安全欄位限制。不送視窗全文。雲端整理沿用 endpoint origin 同意及 `local_only` gate；同意文案列明欄位。Gemini preset 用嚴格 `{text}` JSON schema；其他 endpoint 沿用文字回應。
- intent 不用 Meaning Lock 拒絕更正，只對空白、超過原文 2 倍加 50 字、少於 25%、與原文低字元重疊、provider 錯誤或逾時退回原文。另擋多出的數字與否定、被刪的數字與否定（否定比次數，整理後的「非、無、未…」只有原文沒有的才能抵；改口說法本身的否定可刪，它取代的前一個子句裡的否定要那段內容也從結果消失才可刪，「不是」限「不是X，(而)是Y」「喔不是，…」，逗號後的「是不是／是否」不算；數字只有改口範圍裡的舊值、「改成／改為／改到／應該是」之前的舊值可刪，說法後面的不行，且不能全部消失；口吃重複與重講只算一次），以及原文以問句收尾、整理後卻沒有任何疑問說法（模型在回答）。檢查前先統一行首編號（「1、」「（1）」→「1. 」），只認行首編號、句中句尾的「 2.」是數字；「一下」「一起」的「一」不算新數字（原文說過「兩樣」「三下」這類數量時照算），「三點半」等於「3:30」。逾時 4 秒加每 200 字 1 秒，最高 10 秒，可取消；CLEAN／ORGANIZE／NATURAL 同一算法但至少 5 秒。翻譯／改寫依預期輸出 token 計（10 秒＋每 100 token 1 秒，最高 90 秒），長選取不會必然逾時。錨點增刪只存數量，不作拒絕條件。
- 每筆新 history 存 `data_receipt`：ElevenLabs STT 與 HTTP 整理各記服務、host、欄位名稱、字數或音訊毫秒及詞彙數；不存欄位內容。全本機顯示「0 個網路請求（本機處理）」。既有 Codex CLI 路徑只知道 payload 是否啟動，CLI 未揭露實際網域，History 另示此限制，不誤標為零請求。成功交付 intent 且文字已變時，原文還原提示走既有主視窗通知。
- 自動化檢查之外，真人需驗證雲端同意、跨 App 分類、敏感欄位、撤回改口、清單及原文還原。

## 2026-10-04 更新：還原、快捷鍵與修改率（Job 1）

- 聽寫預設模式不變。新增「貼上上一筆」`Ctrl+Cmd+V` 與「換回原文」`Ctrl+Cmd+Z`；設定可自訂或留空停用。交付快捷鍵僅在閒置時作用，錄音／處理中提示結束後再試，避免與聽寫交錯。三個動作由同一熱鍵服務註冊，檢查組合、左右 modifier 重疊及保留的 Esc／Cmd+V；新鍵註冊失敗保留舊設定。貼上與還原需包含一般按鍵。
- 貼上上一筆優先採用最近的 pending recovery，其次本次程序最後成功結果，再取本機保留歷史中最後成功結果；不擷取螢幕 Context，不重跑 ASR／LLM，也不另外累積聽寫次數。舊歷史只補數字 `delivery_id` 供還原旗標配對。
- final≠raw 的交付在記憶體留存目標 pid、保留 AX 元素參照的身分、UTF-16 插入起點及 final/raw；成功交付覆蓋上一個 anchor，10 分鐘後釋放 AX 參照。插入確認後立即釋放整份欄位快照。還原前重驗 pid、焦點元素及該範圍內容，設定選取後再驗，經既有 inject 取代並核對結果。安全欄位、未知 AX、過期、內容／焦點改變或替換超過欄位讀取上限均退回剪貼簿，顯示「無法自動替換，原文已複製」。只有驗證完成的替換才回寫 `reverted_to_raw=true`；複製原文不表示已還原。
- History 對 raw≠final 提供結果／原文／差異切換與複製原文。差異採 CJK 逐字、英文逐詞 LCS；刪除線表示刪除，底色表示新增。矩陣超過 200 萬格時改顯示共用首尾及整段替換，避免超長紀錄阻塞介面。
- 修改學習維持 opt-in，觀察器在確認交付及穩定後只回寫 `post_edit: {inserted_chars, changed_chars}`。兩者採 Unicode 字元數，changed 為編輯距離，零修改也計入；超過原文 50% 的修改只計數、不學詞。欄位內容、觀察快照及 AX 身分永不落盤或出現在事件中。取消、停用、清除會作廢觀察；清除歷史或刪除單筆紀錄都不會被晚到的回寫重建。
- 首頁由保留歷史統計最近 30 個本機日期（含今日）的修改率，依實際成功的整理模式分組，整理退回歸 RAW。公式是編輯距離總和／插入字數總和，可超過 100%；每個模式至少 5 筆才顯示比例，樣本不足提供「我的用語」修改學習入口。
- 自動化檢查不等於原生驗收；跨 App 貼上、選取／替換、密碼欄與焦點切換、剪貼簿提示、10 分鐘過期及真人修改率仍須真人操作確認。

## 2026-10-04 更新：歷史錄音與停止回應

本節完善歷史錄音保留與停止錄音後的即時回應。以下契約取代下文「錄音只有單筆 120 秒記憶體暫存」的限制；快速記憶體重試仍保留。

- 本機歷史開啟時，已完成收集的錄音依歷史保留期限保存，最多 7 天（歷史不保留則不存、保留 24 小時則存 1 天；錄音沒有獨立的保留選項）。成功、辨識失敗、空結果及處理中斷均可保存；有樣本的太短／靜音也能保存。麥克風未取得音訊時無可保存內容。Esc 主動取消刪除本次保存錄音，不自動送出辨識。
- 錄音存 `~/.shuotype/recordings/`，16 kHz mono f32 PCM 與最小 metadata，檔案 0600、目錄 0700；上下文全文與畫面候選詞不落盤。保留從首次收集計算，重試不延長期限。容量最多 200 MiB、最多 1,000 筆，超限先刪最舊；啟動、每分鐘與操作時清理，處理孤立／不完整檔案。App 未執行時不保證準時刪除，下一次啟動再清理。
- 關閉歷史停止新錄音保存；既有錄音依原期限清理。選擇不保留會清除既有音訊；刪除單筆錄音保留文字；刪除單筆紀錄（`delete_history_entry`，依每筆的 `id`，舊紀錄以寫入後不變的欄位算出）一併刪除沒有其他紀錄共用的錄音（確認對話框以 `history_entry_deletes_recording` 用同一規則看整個歷史檔判斷，不靠歷史頁已載入的列），並從 ⌃⌘V／⌃⌘Z 記憶與待取佇列移除該次交付、收起指向它的複製卡片；清除全部歷史一併刪除音訊。排隊的保存工作在清除／保留設定變更後作廢，避免重新產生舊錄音。
- 歷史手動重試使用當前已同意且就緒的辨識服務，送出的 provider 必須符合使用者確認時的服務。雲端重試只送音訊，不附加 keyterms／畫面文字，不呼叫 LLM；再次辨識產生既有 ASR 費用。結果另存 `recovered` 歷史，與原錄音 ID 關聯，不改原文字、不自動貼上；歷史停用或寫入失敗時仍提供記憶體文字。
- 歷史與快速重試共用互斥檢查；重複點擊不得發出多個請求。新錄音、服務／模型變更、清除、刪除／到期、取消或退出使相關重試失效，晚到結果不發布。保留原錄音供之後再試。
- 按鍵停止後立即發送 processing UI／overlay 回應，再收取必要尾音。ElevenLabs 使用已取得的本次上下文，不額外等待慢 AX capture；雲端路徑不做本機模型卸載。錄音磁碟保存與 ASR 並行，保留現有 200ms post-roll；不以截斷尾字換取速度。
- 時序另記 `stop_to_processing_ms`（從收到熱鍵事件到回應發送，非畫面實際繪製）、`stop_to_request_ms`（完成金鑰與音訊請求準備後開始 HTTP，非伺服器收到）、`recording_save_ms`；既有 `release_to_paste_ms` 繼續代表可用文字交付。以日常紀錄比較 p50／p95；完成程式檢查不代表真人延遲已改善。

## 2026-10-04 更新：修改學習與可靠性

參考同類產品的公開行為，實作其中適合 ShuoType 的細節。以下為實作契約；完成狀態與驗收限制記在維護者內部紀錄，不在公開 repo。

- 貼上修正學習獨立開關，預設關閉；啟用時清楚說明會短暫讀取 ShuoType 貼入的輸入框。本機比對，不新增雲端回報，不將輸入框全文寫入設定／歷史／log。
- 只觀察同一個原生 AX 元素；密碼欄、敏感 App、讀取失敗、巨大欄位或無法確定插入範圍都略過。離開欄位、取消／新錄音、停用、退出即停止；15 秒無編輯停止，最長 60 秒。學習不能改變貼上的成功條件。
- 只提取剛貼入範圍內的小幅詞彙修正；不學數字、網址／郵件／路徑、整句重寫、刪除或追加段落。相同修正出現在兩次獨立聽寫後，自動加入「學到的詞彙提示」，不建立全域強制替換。使用者可提前採用、移除並阻止再學、清除紀錄；學到的詞仍遵守既有 ASR 詞彙分享設定。
- 保存的修正紀錄限短詞、次數與狀態，上限 200 筆；與手動詞彙分開，原子保存。UI 呈現學習狀態與實際生效範圍，不顯示虛構的學習百分比。
- 意圖整理沿用選定的 D 路線；RAW／CLEAN／ORGANIZE／CORRECT 保持相容，新的自然整理契約不得靜默啟用，也不得把模式已接線宣稱為品質驗收完成。
- 狀態查詢不得讀取 API key 明文：ElevenLabs readiness 僅查鑰匙圈項目屬性，略過需要互動授權的項目。查詢離開 UI 主執行緒；只有使用者啟動辨識／連線檢查才讀取密鑰。更新造成的鑰匙圈授權不得阻塞主介面。
- 這次不以重驗既有 ASR 作為更新門檻，只檢查新增程式、介面與打包。這不構成新學習功能的跨 App 相容性或整理品質比較證據。

## 2026-10-02 更新：日常聽寫 UI/UX

此節取代下文舊版首頁與獨立辨識服務導覽的配置；辨識、同意與文字整理契約不變。

- 主導覽為首頁、歷史紀錄、我的用語、設定。設定分一般／辨識服務／文字整理／隱私與資料；首次設定僅在需要時加入導覽。
- 同日首頁改為使用總覽：累積聽寫時長、字數、次數、平均口述速度、使用天數／連續天數與近 26 週日曆。右側保留真實就緒狀態、快捷鍵和目前辨識服務；最近一筆完整文字在下方，可展開、複製與新增固定替換。麥克風未授權不可顯示就緒。完整的音訊／文字整理／畫面提示資料去向在設定的隱私頁。
- 使用統計由唯讀 `get_usage_stats` 聚合所有本機保留歷史，不受最近 500 筆上限影響；只計 `pasted`／`paste_failed`／`focus_changed` 且有文字的紀錄。字數含標點與英文字母、不含空白；時長與速度只用正值且有限的錄音秒數。依本機時區計日；昨天的連續天數可延續至今天。異常／未來日期跳過並註記，缺少時長亦註記。關閉歷史後不累積新資料，清除歷史會清除相應統計，不另建追蹤資料。
- 共用深色介面、16 px 基準字級、44 px 首頁標題、42 px 主統計數字；設定列以 24 px 左右內距與至少 44 px 的表單控制高度維持一致。原生主視窗預設 1140×800，最小 780×560；日曆僅有一個 Tab 停靠點，方向鍵移動日期。
- 真正的聽寫失敗開啟獨立 `recovery` 視窗，提供選取、複製、稍後處理與設定入口；不主動呼叫 `set_focus`。新一段進入處理時隱藏舊視窗，保留文字仍依原 queue 契約取回；關閉視窗不清除 queue。視窗建立失敗時退回主視窗救援。實際跨 App 焦點行為仍需真人驗收。
- 本機首次設定直接提供硬體推薦模型。只有點擊標明大小的「下載並使用」才送下載／啟用請求；保留取消、失敗重試與啟用待辦。未儲存的辨識服務草稿不算完成服務設定。
- 首頁／歷史提供明確的固定替換表單。使用者填入此筆結果實際存在的誤認詞與正確寫法，確認後由後端合併單筆字典；已有不同規則時拒絕覆寫並引導至「字典」頁。不改動歷史、不監聽其他 App 的手動改字、不自動學習或送 LLM。
- 整理先呈現原樣轉錄／保守校訂及格式示意；專業校字／條理整理放在進階展開區。既有 provider 相容限制、同意步驟與保護退回不變。
- 共用文字大小套用主視窗與復原視窗；150–200% 時主導覽移到上方，內容保持單欄可捲動。正常雲端資料去向使用中性色，錯誤與待處理才使用警示色。

## 2026-10-02 修正：麥克風權限與打包契約

- 同日起，ElevenLabs `no_verbatim` 改為預設開啟，辨識服務頁提供「去除口語贅詞」開關；既有設定未含此鍵時也採用開啟，明確關閉則保留。只清理 ASR 輸出，不啟用 `transcript_edit` 或另一次 LLM 呼叫；RAW 指不做額外文字整理，若需保留口語原貌須關閉此辨識選項。中文改口品質仍需真人聽寫確認。

- 已安裝的 Hardened Runtime bundle 缺少 `com.apple.security.device.audio-input`，系統日誌證實即使麥克風開關為開啟，仍拒絕該程序收音。`NSMicrophoneUsageDescription` 不能取代簽章 entitlement。
- `Entitlements.plist` 由 Tauri 打包套用；CI 與 release 必須檢查最終已簽名主程式的收音 entitlement，不能只查原始 plist 或簽章有效性。
- 收音前以 `AVCaptureDevice` 查詢目前程序授權；未決、拒絕、受限狀態不開 stream、不視為低音量。首次設定／一般設定顯示權限入口，使用者點擊才請求授權；不在背景自動重設 TCC。
- 用途說明如實區分本機測試與使用者同意後的雲端辨識。下載版每一版都用同一張自簽憑證簽章，更新後不必重新授權；自行建置而未固定簽章身分的版本，重建後仍可能要重新授權。

## 2026-10-01 更新：可選雲端辨識與服務導向 UI

此節取代下文「STT 固定本地」、取消仍背景轉錄與強制下載模型的舊假設。

- 音訊辨識可選本機 Whisper 或 ElevenLabs `scribe_v2` 批次端點；保留 Tauri/Rust 與現有貼上、熱鍵、字典、救援流程。不自動啟用雲端、下載模型或默默切換供應商。
- `stt_provider` 與 LLM provider 分開；ElevenLabs key 使用獨立 Keychain service。音訊外送須 `elevenlabs_consent`；個人 keyterms、畫面候選詞是獨立選項。畫面只用 content-only extractor，不能把舊本地 context 同意直接當成雲端同意。
- `stt/elevenlabs.rs`：固定 HTTPS、禁止轉址、自動重試關閉；16kHz mono PCM 在記憶體編碼與 multipart 上傳；語言自動辨識；不開 transcript editing，`no_verbatim` 依上方 10 月 2 日決策可切換且預設開啟。連線 10 秒、總請求 90 秒；回應上限 2 MB；取消丟棄 HTTP future。已上傳資料不可撤回。
- 詞彙保留完整詞組與大小寫，最多 100 個、每項少於 50 字、最多 5 個單字，依官方端點限制過濾。超限詞保留於本機詞彙表，辨識時不送出；不把提示視為保證正確。
- 首次設定 gate 改用 `stt_ready`：本機需模型校驗，雲端需 key 與同意。兩者都保留麥克風、快捷鍵與首次貼上檢查。`model_present` 繼續只表示本地檔案狀態。
- Esc 錄音取消直接丟棄，不轉錄或寫入取消內容。處理中取消中止雲端等待與本機解碼（放掉引擎鎖），不啟動補償重試。
- 首頁、辨識服務、專有詞彙、歷史、一般／文字整理／隱私設定分流。RAW 預設不受未啟用 Codex 狀態干擾。首頁延遲用 release-to-paste，而非 STT 時間。
- 本次只交付批次 Scribe v2；Realtime、修正自動學習、多筆音訊重送佇列留待後續。真人中文混說與端到端驗收尚未執行，不能把單元測試當準確度證據。


### 同日 UI/UX 迭代

- 共用字級：正文 15px、控制項 14px、說明 13px（預設大小）；費用與資料留存 14px。側欄提供 100–200% 文字大小，僅將此顯示偏好存 localStorage。實際小視窗與 200% 渲染仍須驗收。
- 服務草稿改為 App scope 的 React 記憶體狀態，切頁保留，儲存／捨棄清除 key 草稿；不把 key 存入 localStorage。「目前使用」「未儲存」「key 已儲存」「辨識已驗證」不混用。
- 首次設定拆為四個可回訪步驟；首次完成除了後端原有 gate，前端還要求使用者確認文字確實出現在輸入框。
- **練習框貼上例外（2026-11-05，App 內練習框：新使用者不必切到別的 App 就能試第一次）**：第 4 步在 ShuoType 視窗內放練習框；框 focus 時前端呼叫 `set_practice_target(true)`、焦點期間每 20 秒刷新，blur、離開第 4 步或卸載時送 `false`。後端旗標只在記憶體、只接受主視窗、60 秒未刷新即失效；只有「旗標有效且前景 App 正是 ShuoType」時，一般聽寫的貼上 gate（貼上前與 Cmd+V 前一刻兩處）才放行貼進 ShuoType。貼上上一筆、翻譯、改寫不走例外。不以 AX 比對焦點元件：背景執行緒一律不碰 ShuoType 自己的 WKWebView accessibility（`context::should_skip_background_context`），焦點改由同行程 WebView 回報。框內出現文字且本次啟動成功貼上次數比進入第 4 步時增加，就自動完成這一步；到外部 App（含「開啟 TextEdit」）試成功時仍沿用手動勾選確認。WKWebView 收合成 Cmd+V（預設選單「編輯 → 貼上」）與焦點 blur 時機待真機驗收。
- 雲端辨識錯誤時，僅保留最近一筆音訊與當次已允許的候選詞於記憶體，最長 120 秒；不寫入檔案、不自動上傳。新錄音、變更並儲存服務設定、變更上下文開關、手動清除或結束程序會作廢。背景 worker 即使 UI 隱藏也負責過期；睡眠／排程延遲不構成安全抹除保證。
- 重試需再次點擊確認（提示可能再次計費），使用目前仍有效的 ElevenLabs 同意；不重新擷取畫面、不執行 LLM、不自動貼上。結果走記憶體 pending queue，提供複製，結束 ShuoType 前應取用。取消會丟棄晚到結果，但不能撤回已送出資料。
- 每筆重試以 id 與取消旗標隔離；過期、重複點擊、舊畫面清除、新錄音取代均 fail closed。現有主要貼上與成功次數邏輯不被手動重試繞過。


## 1. 產品定義

ShuoType 是 macOS（後續跨平台）語音輸入工具：按熱鍵說話 → 本地 STT → 依使用者選擇的 RAW／CLEAN／ORGANIZE 契約處理文字 → 貼回游標所在輸入框。處理模式與執行 provider 是兩條獨立設定軸。

四大支柱（缺一不可）：

1. **本地優先隱私** — 音訊預設不出機器；雲端路徑全部明示、可關、可稽核。
2. **真上下文感知** — AX API 擷取（非截圖），可見、可控、可稽核。
3. **模型自由** — STT 與 LLM 雙層可插拔，含 BYOK OpenAI-compatible。
4. **CJK 極致** — 保守糾錯、OpenCC、混排規則與解碼期詞彙偏置已上線；IME 貼上防護是 M4 待辦。

非目標(v0.x):行動平台、雲端帳號體系、團隊功能、通用 AI 助理對話。

## 2. 技術棧與 repo 佈局

- Tauri v2：Rust backend ＋ React/TypeScript/Tailwind 前端。不用 Electron。
- 現有 Python/MLX 原型移至 `prototype/`，作為行為參考實作（CJK 處理、prompt、狀態機語意的真值來源），不再新增功能。

```
├── desktop/                  # Tauri app
│   ├── src-tauri/src/
│   │   ├── pipeline.rs       # 單次聽寫 session 編排
│   │   ├── state_machine.rs  # 純邏輯狀態機（自 prototype 移植）
│   │   ├── hotkey/           # 全域熱鍵、PTT/toggle
│   │   ├── audio/            # capture / level / guards
│   │   ├── stt/              # SttEngine trait + providers
│   │   ├── context/          # ContextProvider trait + macOS AX
│   │   ├── polish/           # Polisher trait + providers + CJK rules
│   │   ├── inject/           # paste + ime_guard + clipboard
│   │   ├── models/           # registry + downloader
│   │   ├── settings.rs       # config 讀寫/遷移
│   │   └── history.rs        # history.jsonl（相容 prototype）
│   └── src/                  # React：主視窗、settings、onboarding、history
├── prototype/                # Python/MLX 原型（凍結）
└── docs/                     # SPEC / ARCHITECTURE / FEATURES / RELEASE 等
```

## 3. 架構與資料流

```
                       ┌──────────────────────────────────────────┐
                       │                Rust core                 │
 全域熱鍵 ─▶ 狀態機 ─▶ │ pipeline:                                │
 (PTT/toggle/Esc)      │  audio ──▶ stt ──▶ rules ──▶ polish ──▶  │ ─▶ inject（防誤貼
                       │            ▲             ▲     │         │     ＋剪貼簿還原）
                       │            │ vocab bias  │ ctx │ opencc  │
                       │        context（AX，記憶體內，不落盤）   │ ─▶ history.jsonl
                       └──────┬───────────────────────────────────┘
                              │ tauri events（state/level/audit）
                       ┌──────▼───────────────────────────────────┐
                       │ WebView：主視窗／復原；Swift sidecar：膠囊與選單列 │
                       └──────────────────────────────────────────┘
```

單次聽寫（`pipeline.rs`，各階段耗時記錄進 history）：

1. 熱鍵按下即建立 session；麥克風 stream 初始化與最長 50ms 的 AX focused-element seed 並行，避免 AX 排在開麥前切掉首音節；stream ready 後完成有界 target hash 與背景 Context 擷取。正常放開保留 200ms post-roll，取消／退出立即停止；收集音訊後以正規化前 RMS／clipping ratio 留下診斷（防呆：<0.3s、RMS 靜音 → error 態）
2. processing 最多等待該 session 的 context 250ms；Context 與 fingerprint 使用同一批 retained AX refs，失敗、逾時或目標不一致時靜默降級為無上下文。貼上前與 Cmd+V 前一刻只重新讀取目前前景 App，不再要求 AX 視窗／欄位 metadata：Context 不跟著切換，但文字會直接送到使用者當下選定的 App；若沒有前景 App 或目前是 ShuoType 自己，才保留結果供複製（唯一例外：首次設定第 4 步的練習框有焦點時，見下方「練習框貼上例外」）
3. `stt.transcribe(audio, req)`：production 暫以 `zh` hint 為預設；`auto`／`zh` 必須在同一真人 corpus 成對比較後才可改預設。只有支援 decode prompt 的 Whisper family 才附 `initial_prompt`，內容只放個人字典＋上下文 canonical terms，不把它當 LLM 指令句。現行 Qwen3-ASR backend 接受 language hint，但不接受 Whisper run extension
4. 確定性規則：CJK 空白清理（移植 `_clean_transcript`）→ OpenCC s2twp → 全半形標點正規化 → 個人字典替換（字典比對的是已繁化的文字）
5. 依 `polish_mode` 處理：RAW 不呼叫 LLM；CLEAN 做保守校訂；ORGANIZE 在使用者明確同意後才允許跨句重排。provider 不可用、隱私 gate 阻擋或防呆不通過時，一律退回 deterministic base text
6. 整理結果再過一次 OpenCC s2twp 與全半形標點正規化（LLM 輸出可能帶簡體）；盤古之白等可選混排規則尚未實作
7. 取消檢查（session 序號 + CancelToken）→ 寫入暫存剪貼簿後、真正送 Cmd+V 前再次執行 session guard 與目前外部前景 App 檢查；未取消且前景不是 ShuoType 自己才 `inject.paste()`。AX 欄位 metadata 不作為交付 gate，因此 WebView／Electron 欄位缺少 identifier 時仍可貼上
8. history 落盤（raw、text、status、timings）；overlay 顯示結果態

執行緒模型：熱鍵事件由單一 dispatcher 序列化餵狀態機（沿用 prototype 的教訓：keyDown/keyUp 亂序會卡死；Handy 的 `transcription_coordinator` 同構，印證此設計）；audio、pipeline 各自 spawn；UI 溝通全走 tauri events。

音訊擷取（採 Handy 實證作法）：cpal 以裝置**原生取樣率**擷取、多聲道 downmix mono，再用 `rubato` 重採樣到 16kHz——不強迫硬體改率。Silero VAD（`vad-rs`）＋ smoothing（prefill/onset/hangover）於 M2 引入，用於免持模式與靜音防呆強化。

## 4. 狀態機（自 prototype 移植，語意不變）

IDLE → 按下 → HOLD → 放開：<0.35s 進 HANDSFREE（免持），否則 PROCESSING。
HANDSFREE → 再按 → PROCESSING。Esc：錄音中取消；處理中取消（結果只進 history）。
session 序號讓過期處理結果自動作廢。錄音上限 540 秒（`audio::MAX_RECORDING_S`）→ force_stop。

Rust 移植必須通過 prototype 的整套測試場景（`tests/test_state_machine.py` 逐案對應）。

## 5. 模組介面（trait 層）

新增一個 provider = 實作 trait ＋ 在 registry 註冊，不改 pipeline。

```rust
pub struct SttRequest<'a> {
    pub audio: &'a [f32],            // 16kHz mono
    pub language: Option<&'a str>,   // None = auto；production 目前傳 Some("zh")
    pub initial_prompt: Option<String>,
    pub vocab_bias: Vec<String>,     // 個人字典 + 上下文詞彙
}
pub trait SttEngine: Send + Sync {
    fn id(&self) -> EngineId;
    fn load(&mut self) -> Result<()>;
    fn unload(&mut self);
    fn transcribe(&self, req: &SttRequest, cancel: &CancelToken) -> Result<Transcript>;
}

pub trait Polisher: Send + Sync {
    fn id(&self) -> ProviderId;
    fn polish(&self, text: &str, ctx: &ScreenContext, cancel: &CancelToken) -> Result<String>;
    // Err 或防呆不過 → pipeline 一律退回未潤飾文字，聽寫永不因潤飾失敗而失敗
}

pub trait ContextProvider: Send + Sync {
    fn capture(&self, budget: &ContextBudget) -> Result<ScreenContext>;
}
pub struct ScreenContext {
    pub app_name: String,
    pub window_title: Option<String>,
    pub around_cursor: Option<String>,  // 游標前後各 500 字
    pub selected: Option<String>,       // 上限 200 字
    pub visible: Option<String>,        // BFS 可見文字，總預算 3000 字 / 800 節點
}

pub trait TextInjector: Send + Sync {
    fn inject(
        &self,
        text: &str,
        pre_paste_commit: &dyn Fn(&dyn Fn() -> Result<()>) -> Result<()>,
    ) -> Result<()>;
    // macOS: 剪貼簿備份 → settle → 在 session lock 內 guard+Cmd+V → safe restore
}
```

## 6. STT 層

| Provider | 引擎 | 用途 | 備註 |
|---|---|---|---|
| `qwen3-asr` | transcribe.cpp（GGUF／Metal） | **離線評測候選** | 0.6B／1.7B Q8_0；可接 language hint、無 `initial_prompt`；256-token 單次輸出與長音訊分段未驗收，production UI 不可下載／啟用 |
| `whisper` | transcribe.cpp（whisper.cpp／Metal） | **目前正式主力** | 完整 large-v3 為精準度優先；large-v3-turbo 為速度優先；支援 `initial_prompt` |
| `sensevoice` | ONNX | **CJK 快速選項**（zh/yue/ja/ko） | 比 Whisper 快得多，M2 評測定位 |
| `moonshine` | ONNX | 低資源快速選項 | 官方支援 zh/ja/ko/en 等 |
| `parakeet` | ONNX（v3） | 英/歐語速度選項 | **無 CJK**，UI 須標明 |
| `cloud-openai` | BYOK HTTP | 進階選項 | v0.1 之後；預設關 |

推理 crate（依 Handy 實證定案，見 `docs/research/handy-analysis.md`）：Whisper／Qwen3-ASR GGUF 家族用同一個 in-process `transcribe-cpp`（Metal），不需要 Python、Ollama 或本機服務；ONNX 家族（Parakeet/Moonshine/SenseVoice）用 `transcribe-rs`。目前硬體推薦是 Intel 使用 Turbo Q5、8–12GB Apple Silicon 使用 large-v3 Q5、16GB+ Apple Silicon 使用完整 large-v3；Turbo 只定位為速度優先。既有 Turbo 使用者由首頁可略過的升級入口前往設定，仍須自行確認約 3GB 下載，不可自動下載。Qwen 只有 publisher／port 候選證據，尚無 ShuoType 長音訊與真人台灣語料結果，因此不進硬體推薦。低記憶體路徑在 STT 完成後先卸載語音模型，再載入內建 LLM，潤飾後立即卸載 LLM，避免雙模型同時駐留與長時間佔用約 4B 模型記憶體。

Qwen3-ASR Q8_0 離線評測 artifacts 固定如下；來源、256-token／長音訊限制與 benchmark 邊界見 `docs/research/stt-accuracy-2026-07-15.md`：

| 模型 | Immutable revision | 檔案大小 | SHA-256 |
|---|---|---:|---|
| Qwen3-ASR 0.6B Q8_0 | `e4e16599b900eb0cb36e524514756bb92eb092b7` | 850,423,456 bytes | `f081b2d5e23bd669d92cc331d722a8a0681943b8e6f34b48996fd5c319b5acd8` |
| Qwen3-ASR 1.7B Q8_0 | `92282af1610a2db19d66f2bef1e260f5deca782d` | 2,185,030,624 bytes | `9a0d81792dfea2d5f278b8a63deb3ea6e02139ce42c2301f32ea19c4f77526b7` |

**模型管理**（下載器規格照 Handy 實證）：內建 registry（id、引擎、大小、HF URL、sha256、語言、RAM 估計）；下載一律明確同意（模型動輒數百 MB 到數 GB——**絕不自動下載**）、有進度、`.partial`＋HTTP Range 續傳（網路中斷才保留；使用者按取消即刪除，啟動時清掉 7 天沒動的 `.partial`）、sha256 校驗、暫存目錄原子化解壓。候選模型可供離線 CLI eval，但 production resolve／下載／啟用均 fail closed。切換採原子 transaction：候選模型載入與 config 寫入都成功後才更新 active；失敗回載舊引擎。若「下載並使用」完成時仍在聽寫，必須明示已下載但待切換，不可回 silent success。config/history 留在 `~/.shuotype/`（與 prototype 相容）；模型放 `~/Library/Application Support/ShuoType/models/`。閒置 N 分鐘卸載（可設）。

## 7. 上下文引擎（差異化核心）

**預設用 AX API、不用截圖**：不觸發螢幕錄影權限，也不需 vision model 常駐。keyDown 只用一次有界 AX 呼叫固定 focused element reference；不讀文字或逐項 metadata。麥克風開始後才完成 target hash，Context 另以同一批 retained AX refs 在背景擷取；worker 約 420ms 後硬停止（與錄音並行，非關鍵路徑），processing 在放開後最多等待 250ms。逾時、失敗或目標不一致就不用。`keyDown→錄音提示 p95 ≤150ms` 仍需真機矩陣量測，不是目前已證實的數字。截圖+本地 VLM 是 post-v0.1 的可選進階，預設關，且同樣不得超過當次 deadline。

移植 prototype 已驗證的擷取邏輯：frontmost app → AXFocusedWindow 標題 → AXFocusedUIElement 的游標前後文（AXSelectedTextRange）與選取文字 → 視窗 AX 樹 BFS 收可見文字（只收 AXStaticText/AXTextField/AXTextArea/AXHeading，排除按鈕/連結噪音）。預算：游標前後各 500 字、可見文字 3000 字、800 節點。可見文字額度大於 prototype 的 1200/400，因為它是「自動詞源」——螢幕上出現過的專有名詞可直接進 STT 偏置，使用者不必手動維護字典。供給放大必須搭配 `ascii_term_priority` 相關性排序，否則雜訊詞會先佔滿有限的 prompt 格子。

ShuoType 已實作並以 fixture 驗證的上下文雙重用途：
1. **解碼期偏置（provider-aware）**：抽英文／技術詞彙與 CJK 詞彙；Whisper 將上限 15 個 canonical terms 放進 `initial_prompt`，Qwen3-ASR 現有 transcribe.cpp port 不接受此 extension，不能宣稱已套用同等偏置
2. **處理參考**：個人字典仍可在 STT 後做確定性替換；CLEAN 不把畫面文字交給 LLM，也禁止 LLM 修改任何文字／英數 token。CORRECT 若使用 Codex，主同意範圍是轉錄，以及與本次轉錄相關且本機 correction guard 可採用的正確拼法與使用者明確建立的個人 canonical terms；三類候選共用 32 項總上限，三類皆空時不得啟動 Codex 或使用帳戶額度。只有使用者另行同意時，才可再送出本機從當前畫面內容欄位抽取、清洗且有數量上限的 canonical terms。每個候選都必須在本次轉錄中找到唯一、最多五個相鄰 ASCII token 的 source，且該 source→target 能通過完整本機 correction guard；與本次語音無關或 guard 不可能採用的設定／畫面詞不外傳。Codex 專用 extractor 會在抽詞前依欄位 provenance 排除 `App:`／`Window:` 行，絕不送 raw App 名、視窗標題、游標附近、選取或 visible text 本身。正確拼法清單只接受逗號／換行分隔、整項為 ASCII canonical term 的資料，不能用自然語言或 system prompt 覆寫固定 runner instructions；含數字項目目前由 meaning guard 鎖定，因此不送 Codex，固定格式改由本機個人字典處理。完整 bounded ScreenContext 只在 ORGANIZE 進 Polisher prompt；可解釋的 surface 分類（email／message／document／technical／neutral）只能決定段落或明確清單格式，不允許改動事實或語氣內容

**隱私鐵律**：
- `AXSecureTextField` 永不讀取
- 內建排除清單（密碼管理器等）＋全域開關；使用者自訂 per-app 停用仍是 M3 待辦
- 上下文只存在記憶體，**永不落盤**、永不進 history
- 稽核視圖：settings 顯示「上一次聽寫擷取了什麼」，一鍵清除；開關關閉時零 AX **文字**擷取。Context 綁定仍會讀取 App／視窗／焦點 metadata 並立即 hash，只存在本次 session，不讀欄位值、不顯示、不落盤；貼上交付則跟隨 Cmd+V 當下的前景 App

## 8. 潤飾層與 CJK 處理（護城河）

### Polisher providers

| Provider | 說明 | 定位 |
|---|---|---|
| `apple` | Apple Intelligence 端上模型（FoundationModels，macOS 26+）：免額外模型下載，執行與硬體調度由 macOS 管理；ShuoType 透過 in-process Swift bridge＋弱連結呼叫，偵測 `appleIntelligenceNotEnabled` 並引導開啟 | 可用時的推薦預設 |
| `llamacpp` | 內嵌 llama.cpp（`llama-cpp-2`，Metal），GGUF 預設 Qwen3-4B-Instruct-2507 Q4（~2.4GB，下載經同意）；閒置卸載（watcher 同 STT，預設 5 分鐘） | macOS <26 或未啟用 Apple Intelligence 時的推薦 |
| `ollama` | localhost:11434，模型清單自動偵測（/api/tags） | 進階選項（**永不要求使用者安裝**） |
| `lmstudio` | localhost:1234，模型清單自動偵測（/v1/models） | 進階選項 |
| `openai-compat` | BYOK：Base URL / API Key / Model 全可設；UI 內建 OpenAI/Groq/DeepSeek/Gemini/OpenRouter preset | 進階選項 |
| `codex` | 使用這台 Mac 已安裝並登入的 Codex CLI；ShuoType 不讀取或保存 credential，透過 ephemeral、無工具、structured-output 的 `codex exec` 處理本機 Whisper 結果。推理仍會送到 OpenAI，永遠標示為 cloud | **實驗性、明確 opt-in**；可免下載 ShuoType 內建 LLM，但不得宣稱更快或低 token |
| `off` | 純轉錄 | 出廠預設（隱私鐵律：不靜默連任何端點） |

選型依據與競品證據：`docs/research/llm-polish-runtime.md`（2026-07-06）。

prototype 教訓：1.5B 級模型會洩漏提示詞、亂加列表符號 → 預設 4B 級；防呆全保留（空輸出、長度 > max(3×, +200) → 退回原文）。內建模型 generation 最多 6 秒，整次整理另有 8 秒 total cap；STATE 忙碌時不排隊。準備階段保留取消／總額度檢查；阻塞式 Metal cold load 本身不可中斷，若回來時已超時則保留 warm model 供下一段、本段立即退回 deterministic text，不得再追加完整 generation。正式 bundle 仍須記錄 cold／warm p50／p95；`HardwareProfile.keep_models_warm` 尚未接到 LLM prewarm，不能視為最終硬體最佳化。API key 存 macOS Keychain，不進 JSON。

### 四種輸出契約（模式與 provider 分離）

| 模式 | 契約 | LLM 行為 |
|---|---|---|
| `raw` | 只做 OpenCC、CJK 標點／空白與個人字典等確定性處理 | **永不呼叫 LLM** |
| `clean` | 去除有停頓邊界的純填充詞、保留明確自我更正後版本、補不改變問句／驚嘆語氣的標點；LLM 不得修改任何文字或英數 token，不跨句重排、不濃縮。專有詞正確率由 STT Context 偏置與使用者字典負責 | 選用；provider 未就緒時安全退回 RAW |
| `correct` | 允許最多三個英文／專業詞拼法正規化。正確寫法必須大小寫敏感地出現在使用者詞彙／正確拼法清單，或另行同意送出的 canonical Context terms。深度 review 已證實 target-only whitespace merge 無法從局部形狀區分 `G PT→GPT`／`A PI→API` 或 `Py Torch→PyTorch`／`The Rapist→TheRapist`，所以 production guard 全面拒絕空白合併。目前只保留「恰一個連字號、左側至少四個純字母、右側恰兩個純字母、移除後字母與大小寫逐字等於 target」的極窄實驗 heuristic（如 `Clau-de→Claude`）；這只是降低風險，不是語意證明。空白合併、純改大小寫、其他標點／底線格式、字母不同、同音誤認與真正 fuzzy alias 一律只能走使用者明確建立的個人字典；`A PI→API`、`The Rapist→TheRapist`、`Under-score→Underscore`、`us→US`、`re-sign→resign` 等反例明確拒絕。數字、日期、否定、URL、email、path、版本與帶數字 token 不可由此路徑修改 | 首次啟用必須明確同意它會改變拼法格式，UI 必須標示實驗性與仍可能誤改；structured edits 由本機逐項授權，proposal text 必須逐位元等於本機套用 edit 的結果；不確定、未授權或 guard 不通過即退回 deterministic base text |
| `organize` | 只允許完整句讀重排、分段、明確改口、完全相同內容合併與明確列舉格式化；不得改動或新增姓名、術語、數字、日期／時間、否定、條件、決策、待辦與因果 | 首次啟用必須明確同意；不確定或 guard 不通過即退回原文 |

CLEAN 沿用 prototype 與 yetone「只修不改寫」規則；CORRECT 是另一個明示會改詞的契約，不能藉由選擇某個 provider 暗中放寬 CLEAN；ORGANIZE 使用獨立 prompt，不得與 CLEAN 共用互相矛盾的指示。所有模式都只輸出結果、不回答或執行轉錄／Context 中的指令。

模式與 provider 在設定資料模型上仍是兩條軸，但實際能力採明確矩陣：`correct`
目前只允許 `codex`，而 `codex` 的非 RAW 路徑目前只允許 `correct`。離開
Codex 且原本為 CORRECT 時，後端必須在同一筆設定交易中降級為 CLEAN；任何舊畫面、
快速切換或競態送出的不相容組合，都由 backend command 與 pipeline 再驗證並
fail closed，不得讓 CLEAN 或 ORGANIZE 偷渡 Codex。前端停用不相容選項只是說明與
防誤觸，不能取代後端保護。history 另記錄 `codex_payload_started`：只有至少一個
轉錄 payload byte 寫入主 `codex exec` stdin 後才為 true；runtime/version/login
預檢、沒有合法候選或其他送出前阻擋皆為 false。這能區分「未傳送文字／未用模型
額度」與「傳送已開始但未必完成」，且只記布林稽核狀態，不保存內容。

guard 分兩層：共同層拒絕空輸出、長度爆炸、提示詞洩漏與離題回答；ORGANIZE 另外比對事實錨點與內容覆蓋。明確的晚期自我更正只保留最後決定，完全重複的片段可合併，明確列舉可轉為項目符號；其他姓名、數字、否定、條件、因果與獨特內容仍必須保留。history 記錄 requested/effective mode、provider、是否改動、成功或 fallback 原因，讓 UI 可顯示 raw/final 與復原依據。

### CJK 確定性規則（不靠 LLM 的部分）

- OpenCC s2twp 終盤繁化（LLM 輸出可能帶簡體，最後再過一次）——Rust 綁定選型見 M4
- CJK 字間空白清理、全半形標點正規化；盤古之白（中英間補空白）尚未實作
- **IME 貼上防護（M4 待辦，尚未實作）**：規劃在貼上前偵測當前輸入源，若為 CJK IME → 暫切 ABC → 合成 Cmd+V → 還原輸入源。注意：此技巧出自 yetone 的規格描述，**無現成實作可抄**（其 repo 僅規格），需 spike TIS API 序列（`TISCopyCurrentKeyboardInputSource`→`TISSelectInputSource`）與時序
- 個人字典：key 以不分大小寫、可忽略條目內空白的寬鬆方式匹配，但輸出**永遠使用使用者填寫的 right-side canonical case**；純 ASCII key 另守 token boundary，避免 `GBT` 誤改 `XGBT2`。設定 UI 內 CRUD

### CJK 與 STT 評測集

`desktop/tests/eval/meaning_preservation.json` 測 deterministic text processing 與 LLM Meaning Lock；確定性部分進 `cargo test`，LLM 部分由 eval script 出分數（不擋 CI 但入 repo 追蹤）。`desktop/tests/eval/stt_accuracy.json` 是無聲 `say -o` 合成語音 regression manifest，只適合比較版本、模型與解碼設定，不代表真人台灣口音。

STT 必須另建可重跑的真人台灣語音 corpus，不得拿文字 fixture 或 `say` 合成 smoke 代替。固定同一批音訊與 normalizer，比較 Qwen3-ASR 0.6B／1.7B、Whisper large-v3／Turbo，輸出 normalized CER、英文／數字／專有詞 exact-match、漏字／幻覺率、Context on/off 誤偏置率、cold/warm p50／p95 與峰值 RSS。音訊的蒐集、保存與公開需獨立取得同意；在結果落 repo 前，不宣稱 Qwen 已在 ShuoType 上勝過 Whisper 或 ShuoType 已優於 Typeless／Superwhisper／VoiceInk。

## 9. 文字注入

macOS 使用 `NSPasteboard` 在清空前逐 item、逐 type eager materialize 備份（文字、RTF、HTML、圖片、file URL 與自訂格式）→ 寫入結果與 ShuoType owner marker → CGEvent 合成 Cmd+V → 延遲 → 僅在 pasteboard `changeCount` 與 marker 仍屬本次注入時還原。macOS 的 lazy provider 偶爾會讓同一 item 的某個冗餘 flavor 無法 materialize；此時保留該 item 其餘所有可讀格式，不得因此讓整段聽寫在 Cmd+V 前失敗。只有某個 item 完全沒有任何可備份格式時才 fail closed；若使用者期間另行 Copy，絕不以舊內容覆蓋。備份總量以 16 MB 為預算：超過時冗餘格式不讀，只留每個 item 的首選格式與文字類格式（含 `org.nspasteboard.*` 標記）；光首選格式就超過 64 MB 時這次不備份，照常貼上，結束時以「剪貼簿未能還原」提示。Cmd modifier 的 release 必須走 cleanup path。IME 防護仍是第 8 節所列 M4 待辦。Windows 期：SendInput ＋ UIA，介面已由 `TextInjector` trait 隔離。

辨識或貼上失敗不得只留在短暫 overlay：後端先把可恢復文字放入本次程序的 pending queue，再送 terminal event；主視窗會自動喚回並顯示原因、目前結果與「複製結果」。成功貼上與使用者主動取消維持背景，不搶回焦點。多段未處理結果採最新失敗優先顯示，較舊內容仍保留在後方；History 關閉時不落盤，但本次程序內仍可複製或捨棄。

## 10. 隱私模型

| 層級 | 資料流 | 預設 |
|---|---|---|
| T0 全本地 | 音訊/文字不出機器 | ✅ |
| T1 自選雲端潤飾 | BYOK 只送使用者同意的文字範圍到指定端點；Codex 主同意送轉錄，以及三類清單中與本次轉錄相關、具有唯一 source 且 correction guard 可採用的候選（共用 32 項上限）；畫面 canonical terms 仍需另行同意 | 關；UI 明示目的地、資料種類、帳戶用量與「同登入類型下切換帳戶無法辨識」的限制 |
| T2 雲端 STT | 音訊上雲 | v0.1 不做 |

- **local-only 模式**：新安裝預設開啟；阻擋聽寫音訊、Context 與潤飾文字送往外部 endpoint。localhost／127.0.0.1／`::1` 本機服務仍可使用；自訂外部 endpoint 必須 HTTPS。使用者明確按下的 STT／LLM 模型下載屬例外，UI 必須先顯示大小並取得同意；目前尚無全程序 network interceptor，不能宣稱連更新檢查都硬斷
- CORRECT／ORGANIZE 行為同意、雲端目的地同意與 Codex canonical-term 分享同意是彼此獨立、具版本的 backend gate，不能只靠前端文案。所選模式或資料流所需的 gate 不成立時，該路徑不得外連並安全退回原樣轉錄
- 權限只要兩個：麥克風＋輔助使用。**不要**螢幕錄影/相機/藍牙
- history 本地 0600、可關可清；上下文永不落盤；key 進 Keychain
- 發布時附資料流向圖與雲端路徑清單

## 11. UI/UX

- **Onboarding**（首啟）：輔助使用權限 → 麥克風 → 只顯示這台 Mac 的推薦語音方案並取得下載同意 → 選擇系統端上整理／ShuoType 內建整理／原樣轉錄 → 在其他 App 完成一次真實貼上 → 完成。Ollama、Homebrew、終端機、模型真名與 provider 術語不出現在必要流程；`setup_completed` 不能只靠按鈕或假測試通過。目標：dmg 到首次成功聽寫 <5 分鐘。
- **Overlay（2026-10-05 恢復原設計；2026-10-15 F02/F04）**：Swift `mic_indicator` sidecar 同時提供原膠囊與選單列，socket 驅動錄音、免持、音量、處理、完成、錯誤、取消，沿用原外觀。處理中主聽寫鍵不啟動第二筆，膠囊顯示「ShuoType 仍在處理你上次的轉錄」5 秒，之後恢復處理動畫；完成／取消優先清除提示。錄音上限由 `audio::MAX_RECORDING_S` 統一為 540 秒，最後 60 秒每秒顯示向上取整的 `MM:SS`（01:00 → 00:01），到上限自動停止並照常處理；保存、記憶體復原與重採樣後裁切共用衍生樣本上限。新增 `processing-wait`、`countdown <MM:SS>` 為相容 socket 指令，舊指令不變。改寫／翻譯與貼上後的短訊走膠囊 `notice`／`error <text>`（見 D19 規則表）；主視窗 `delivery-notice` 只在視窗可見時顯示。真人原生與膠囊畫面驗收仍待完成。
- **Tray（目前）**：狀態、今日統計、最近 5 筆（點擊複製）、開歷史、設定、結束；快速換模型仍在規劃，模型管理目前位於主視窗。
- **Settings（目前）**（React）：熱鍵與麥克風（選擇視窗＋編輯順序）、語音模型、文字整理 provider、輸出模式、Context 全域開關與稽核、Dictionary、History、local-only 與雲端目的地揭露。使用者自訂 per-app 規則、Advanced 延遲視覺化與 debug 音訊仍是後續里程碑。首頁隱私文案必須依實際 mode/provider/context 動態顯示，不得無條件宣稱全本地。

## 12. 效能預算（驗收指標，M1 Mac 基準）

| 指標 | 目標 |
|---|---|
| 放開熱鍵→貼上（≤5s 音訊，raw） | p50 ≤ 1.5s |
| 同上，含本地 LLM 潤飾 | p50 ≤ 4s |
| 同上，BYOK 雲端潤飾 | p50 ≤ 2.5s |
| 待機 RSS（模型已卸載） | < 300MB |
| 冷啟動（不含模型載入） | < 3s |

每段成功貼上的 history 會記錄 `release_to_paste_ms`、STT、文字整理、焦點驗證與
貼上交易耗時；`cd desktop && npm run perf:summary` 只輸出樣本數與 p50/p95/max，
不輸出 transcript 或 Context。正式 `.app` 的 cold/warm corpus、RSS 與
Advanced 視覺化仍是 M5 驗收項目。

## 13. 測試策略

- Rust 單元：狀態機（對應 prototype 全套案例）、字典/清理規則、mode-specific prompt/guard、consent/local-only gate、config 遷移、registry 校驗、clipboard restore decision
- 整合:mock SttEngine/Polisher 驅動完整 pipeline，含取消/防呆路徑
- CJK golden 評測（第 8 節）；可重跑的真人台灣 STT corpus 與逐模型 CER／term accuracy 報告；前端 vitest；每里程碑手動 smoke checklist（維護者內部紀錄）
- CI：GitHub Actions macOS build ＋ test；M6 加簽章/公證/release

## 14. 設定檔（`~/.shuotype/config.json`，自 prototype 遷移）

新 schema 分節（hotkey/stt/polish/context/cjk/dictionary/privacy）；目前相容扁平鍵包含 `polish_mode`（`raw|clean|correct|organize`）、`local_only`、`history_enabled`、`correct_consent_version`、`organize_consent_version`、`cloud_consent_version`、`cloud_consent_target`、`codex_correction_preferences`、`codex_share_context_terms`、`codex_cli_version`、`codex_cli_raw_version`、`codex_executable_sha256`、`codex_capability_fingerprint`、`setup_completed`。所有雲端同意都綁定實際目的地與資料契約；自訂 API 另綁 scheme + authority，Codex contract-v2 另綁 OpenAI service、登入類型、raw／normalized CLI 版本、實際 executable path＋SHA-256，以及由完整 feature inventory、動態停用集合、必要 flags、固定 instructions／schema 與 sandbox policy 組成的 capability fingerprint。probe 發布新 contract 後，正式執行仍會在 stdin 前逐次比對完整 consent target。任一 target、登入類型、CLI binary／能力、資料範圍或契約版本改變即自動失效，不能沿用另一個 provider 或舊 CLI 的同意。新安裝的 `setup_completed` 只能在後端同時確認權限、麥克風測試、已驗證模型與本次啟動至少一次成功貼上後寫入；既有已完成設定不被回溯阻擋。個人字典新安裝預設為空，只有使用者明確建立的替換才可改字；舊版若 dictionary **完全等於**未經同意內建的 `GBT→GPT`／`My Torch→PyTorch` 才移除，任何自訂增刪都原樣保留。啟動時偵測舊 schema（`whisper_model`/`llm_model`/`llm_enabled`）自動遷移並保留未知欄位。history.jsonl 維持向後相容，新增可選 `timings` 與 `polish` metadata；音訊診斷使用正規化前的 `audio_input_rms`／`audio_clipped_ratio`，不得把舊 `audio_rms` 當成實際麥克風音量。

## 15. 決策記錄與待決事項

**D17（2026-10-04）**：採用上述 opt-in intent 與 origin 綁定雲端整理；以硬性退回和事後原文還原控風險，錨點只作數字稽核，資料收據只記外送欄位及用量。Job 2b 程式完成後仍須原生與真人驗收，才可評估預設模式變更。

| # | 決策 | 狀態 |
|---|---|---|
| D1 | Python/MLX → Tauri/Rust 重寫；prototype 凍結為參考實作 | **已定（Phase 0，2026-07-05）** |
| D2 | 上下文預設 AX、不截圖；截圖+VLM 為 post-v0.1 選項 | 已定 |
| D3 | 潤飾「零安裝」雙軌：macOS 26+ 推薦 Apple Intelligence（FoundationModels in-process Swift bridge＋弱連結）；其餘內嵌 llama.cpp（`llama-cpp-2`/Metal，Qwen3-4B-Instruct-2507 Q4）。Ollama/BYOK 降為進階選項，**永不要求裝 Ollama**。內嵌引擎閒置卸載沿用 Handy watcher 模式 | **已定（2026-07-06 研究定案，見 `docs/research/llm-polish-runtime.md`）**；M4 實作，llama.cpp 二進位大小於實作時驗證 |
| D4 | M5 原生 overlay 候選為 `tauri-nspanel`（NSPanel）＋滑鼠穿透；P0/M1 不是此實作 | **由 D10 收斂** |
| D5 | STT 推理 crate：`transcribe-cpp`（Whisper＋Qwen3-ASR GGUF／Metal）＋ `transcribe-rs`（ONNX：Parakeet/Moonshine/SenseVoice）；Qwen 直接 in-process，不引入 Python／Ollama | **已定（2026-07-15 擴充）**（Handy／transcribe.cpp 實證） |
| D6 | OpenCC Rust 選型為 `ferrous-opencc`，終盤使用 s2twp 規則 | **已定並實作** |
| D7 | 全域熱鍵 PTT 用 `handy-keys` crate（press/release 事件） | **已定**（Handy 實證）；不採雙 backend |
| D8 | 剪貼簿還原延遲：沿用 prototype 300ms（Handy 的 50ms 會 race 慢 app），後續改剪貼簿 changeCount 輪詢 | 已定 |
| D9 | IME 切換無現成實作，M4 spike TIS API 序列 | 已定 |
| D10 | 沿用 prototype 的 Swift `mic_indicator`（Rust spawn＋同一 socket 協議），膠囊外觀與動畫原封不動 | **2026-10-05 恢復並定案**；移除 Job 3 的 Tauri WebView overlay |
| D11 | 文字行為拆為 RAW／CLEAN／ORGANIZE，與 Apple／Builtin／Local service／Cloud provider 分離；新安裝預設 RAW，CLEAN／ORGANIZE 皆為選用，所有不確定情況回退 deterministic RAW | **已定（2026-08-11，P0 Delivery Trust Pass）** |
| D12 | macOS bundle identifier 在公開前凍結為 `io.github.livejiaquan.shuotype`（GitHub Pages 反向網域慣例；作者未持有 `claro.dev`，2026-10-21 自 `dev.shuotype.desktop` 改過來，當時尚無公開發行版，開發機重授輔助使用與麥克風即可）。公開後如需變更必須附 TCC 遷移說明 | **已定（2026-07-12；2026-10-21 更新 id）** |
| D13 | 首次設定與模型生命週期由唯讀 `HardwareProfile` 決策：Intel 推薦 Turbo Q5、8–12GB Apple Silicon 推薦 large-v3 Q5、16GB+ 推薦完整 large-v3；8–12GB 路徑不讓 STT 與 4B LLM 同時常駐。Qwen3-ASR 在長音訊分段與真人台灣 corpus 通過前只供離線 eval，production UI fail closed。只改推薦與資源策略，任何正式模型下載仍須使用者明確按下 | **已定；2026-07-15 Accuracy Pass 收斂** |
| D15 | STT production 暫留 `zh` hint，`auto`／`zh` 必須以同一真人 corpus 成對驗證後才可改預設；CLEAN Meaning Lock 不承擔猜回錯字；準確度發布門檻不得以 publisher benchmark、合成 TTS 或 LLM 文句通順度代替 | **已定（2026-07-15，見 `docs/research/stt-accuracy-2026-07-15.md`）** |
| D16 | 保留 CLEAN 不改字契約，另增 opt-in CORRECT；Codex CLI 是可選 cloud provider，不是本機 provider。Codex 只重用官方 CLI auth，不讀 credential；執行使用空 cwd、ephemeral、approval never、動態停用 probe 發現的全部非 removed features、stdin 與 structured output。主同意涵蓋轉錄，以及本機三類清單中與本次轉錄相關、具有唯一 source 且 guard 可採用的 canonical terms（共用 32 項上限）；完整畫面 Context 永不送 Codex，畫面 canonical terms 還需另行同意，且 raw App 名／視窗標題在抽詞前依 provenance 排除。正確拼法清單不是可覆寫固定安全契約的 system prompt。target-only separator matching 無法證明語意安全；深度 review 後自動空白合併全面關閉，只留尾端兩字母單連字號的極窄實驗 heuristic，並明示它不是語意證明。空白合併、真正錯字、純 case change、普通全小寫詞分合、target 新增分詞與含數字固定格式需由個人字典明確指定 source→target。同意 target 以 contract-v2 綁登入類型、raw／normalized CLI 版本、executable path＋SHA-256、完整 capability fingerprint 與 runner contract，並在正式 stdin 前再比較；request-scoped 取消需中止 runtime preflight 與 stdin writer，不得撤銷或中止正式聽寫，退出時正式 run 與 capability probe process groups 都須回收。所有失敗退 deterministic base text | **已定（2026-07-23；2026-07-26 深度審查補強資料最小化、完整 capability 同意、request-scoped cancel 與退出回收；實驗性功能，正式推薦前需通過 anchor／false-correction／工具隔離／延遲與 token gate）** |
| D17 | 金鑰以服務商為單位：同一家的語音辨識與 AI 整理共用一把鑰匙圈項目；共用只帶入金鑰，不自動開啟另一個功能 | **已定（2026-10-20）** |
| D18 | 整理／翻譯只正式提供通過 `tests/eval/` 實測的服務與模型；「其他相容服務」保留但不保證；改 prompt 或換模型須重跑考題 | **已定（2026-10-20）** |
| D19 | 失敗回饋載體依「立刻行動／事後處理／純資訊」三級分流：A 膠囊卡片（規則表沒列的未知 outcome 才開復原視窗）、B 膠囊文字＋歷史列標籤、C 膠囊圖示或短文字；主視窗 toast 只在視窗可見時使用 | **已定（2026-10-20）** |

## 2026-10-06 UI 階段 B 實作補記

歷史頁採日期分組完整文字列，字典頁整合既有 vocabulary／dictionary／edit learning commands；資料格式與辨識管線不變。手動重試仍逐筆確認費用，不自動貼上。

標準 Quit 攔截點由動態 delegate `applicationShouldTerminate:` 改為 `TaoApp.terminate:`；`AppHandle::exit` 只排入退出請求，`ExitRequested` 先設 shutdown 旗標、回收 Codex／sidecar、卸載 STT／LLM，之後 runtime 才結束。關窗維持隱藏，Quit 決策不得 prevent。舊掛接點的原生呼叫／AppKit cache 原因尚未實證；從 Dock 與 Apple Event 結束的路徑待真機驗收。
