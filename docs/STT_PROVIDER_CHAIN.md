# STT Provider Chain 設計草案

狀態：設計草案（2026-10-06）；後續已依此實作，見 `docs/STT_FAILOVER.md`、`docs/STT_OPENAI_COMPAT.md`。以下為當時設計。
目標：使用者可自選多家雲端 STT（BYOK），依「準確度優先」排序，額度用完或失敗時自動往下，最後才退回本地 Whisper。


## 0. 決策更新（2026-10-15 定案）

1. **Gemini 免費層納入。** 隱私風險由使用者自行決定；ShuoType 的責任是透明揭露（見 `docs/research/stt-cloud-providers-2026-10-06.md` §3.1），不替使用者禁止。同意畫面必須明寫「免費層內容可能用於改進 Google 產品並可能被人工審閱」。
2. **第一批供應商：** ElevenLabs（既有）、Groq、Gemini、自訂 OpenAI 相容端點，加本機。Deepgram、Cloudflare、Mistral 等為第二批。
3. **能力差異用「能力表」處理，不用 if/else。** 每家宣告自己支援什麼，UI 與 pipeline 只依能力表行動：

| 能力 | ElevenLabs | Groq | Gemini | 自訂 OpenAI 相容 | 本機 Whisper |
|---|---|---|---|---|---|
| 原生去除口語贅詞 | ✅ `no_verbatim`（預設開）| ❌ | ❌（靠 prompt，不穩）| ❌ | ❌ |
| 詞彙偏置 | `keyterms`，≤100 項，加收 20% | `prompt`，≤224 token | 靠 prompt | `prompt`（依對方）| `initial_prompt` |
| 語言提示 | ISO 639 | ISO 639-1 | 靠 prompt | ISO 639-1 | zh（現行預設）|
| 額外必填欄位 | key | key | key | key＋base_url＋model | — |
| 單檔上限 | 5GB | 25MB（免費）| 內嵌 20MB | 依對方 | 無 |

4. **降級到不支援去除贅詞的引擎：照實輸出**（不補確定性清理），先承認輸出風格會有落差；之後再評估本機贅詞清理。
5. **不替使用者預排「誰比較準」。** 新增的雲端預設排在已設定者之後，由使用者自行調整；準確度排序等真人語料實測後再給建議。
6. **config 相容：** `~/.shuotype/config.json` 同時被 Swift menu bar 讀取，階段 1 只**新增**鍵、不改舊鍵語意；舊的 `stt_provider`、`elevenlabs_*` 繼續寫入並視為權威，新結構由它們推導。（後來 Swift 選單列已不讀設定檔，只讀 `history.jsonl`；`stt_provider` 仍是 `stt_chain()` 推導的來源。）

## 1. 現況（已讀程式碼確認）

- `stt/mod.rs` 有 `SttEngine` trait，但雲端路徑沒走它：`pipeline.rs` 以 `settings.cloud_stt()` 布林值在約 15 處寫死 `"elevenlabs"`，`stt/elevenlabs.rs`（593 行）自成一套（key、同意、錯誤、keyterms、計時）。
- 同意旗標 `elevenlabs_consent`、設定 `stt_provider: "local" | "elevenlabs"`、`data_receipt` 內的 service／host 都是單一供應商假設。
- 結論：加第二家之前，必須先把「單一雲端」泛化成「雲端 provider 列表」，否則每加一家就複製 15 處分支。

## 2. 設計原則

1. **準確度與體驗優先，不為省額度犧牲品質。** 預設排序依準確度；額度只決定「何時往下掉」，不決定順序。
2. **預設仍全本地。** 新安裝不啟用任何雲端；每家雲端逐家同意，同意綁該家 host（沿用 D3 的 origin 綁定精神）。
3. **聽寫不可失敗。** 任何一家出錯都往下一家，最後本地；沿用「潤飾失敗退回原文」的同一哲學。
4. **降級要快、要安靜。** 失敗判定有時限，切換過程使用者只看到一次輕提示，不彈窗。
5. **不為白嫖設計。** 不做多帳號輪替、不繞限額。產品面是「你自己的 key、你自己的順序」。

## 3. 資料模型

```jsonc
// ~/.shuotype/config.json（取代 stt_provider 單值；舊值自動遷移）
"stt_chain": [
  {"id": "elevenlabs", "enabled": true},
  {"id": "deepgram",   "enabled": true},
  {"id": "groq",       "enabled": true},
  {"id": "local",      "enabled": true}   // 永遠存在、永遠最後，不可移除或排到雲端之前以外的位置
],
"stt_consent": {"elevenlabs": true, "groq": false}   // 逐家，取代 elevenlabs_consent
```

- 自訂端點：`{"id": "custom:<name>", "base_url": "...", "model": "..."}`，OpenAI 相容 `/audio/transcriptions`，必須 HTTPS（localhost 例外）。
- API key 一律進 Keychain，每家獨立 service（沿用 ElevenLabs 做法）。
- 遷移：`stt_provider=="elevenlabs"` → `stt_chain=[elevenlabs, local]` 並保留既有同意；`"local"` → `[local]`。

## 4. 抽象層

把 `SttEngine` 擴為可同時承載本地與雲端，或另立 `CloudStt`：

```rust
trait CloudStt: Send + Sync {
    fn id(&self) -> &'static str;
    fn host(&self) -> &'static str;                 // data_receipt 與同意綁定用
    fn ready(&self, s: &Settings) -> Readiness;     // 只查 Keychain 屬性，不讀明文（沿用現規則）
    async fn transcribe(&self, req: &CloudRequest) -> Result<Transcript, SttError>;
    fn capabilities(&self) -> Caps;                 // keyterms? language hint? max 音訊長度?
}

enum SttError {
    QuotaExhausted,        // 429／配額碼 → 本 provider 標記冷卻至重置時間
    Auth,                  // 401／403 → 標記需使用者處理，不重試
    Transient,             // 5xx／逾時／斷網 → 可往下，下次仍先試
    Rejected(String),      // 音訊過長等 → 往下
}
```

兩類 adapter 即可涵蓋多數家：

| Adapter | 涵蓋 |
|---|---|
| OpenAI 相容 `/v1/audio/transcriptions` | Groq、OpenAI、Mistral Voxtral、SiliconFlow、使用者自訂 |
| 專屬 | ElevenLabs（已有）、Deepgram、Gemini、Cloudflare Workers AI |

`Caps` 很重要：ElevenLabs 有 keyterms、Whisper 系有 initial_prompt、有的什麼都沒有。字典與畫面詞彙偏置必須依 provider 能力套用，不能假設每家都吃。

## 5. 降級鏈執行（體驗核心）

```
for p in chain.enabled_in_order():
    if p.in_cooldown(): continue                  // 額度用完／認證失敗的冷卻狀態
    match p.transcribe(audio) with timeout(p.budget):
        Ok(t)                  => return t        // 成功即停
        Err(QuotaExhausted)    => p.cooldown_until(next_reset); continue
        Err(Auth)              => p.mark_needs_attention(); continue
        Err(Transient|Rejected)=> continue
本地 Whisper 保底
```

- **逾時預算分配：** 已由 `docs/STT_FAILOVER.md` §4.2 取代（依實測，上限隨錄音長度變化；總上限不超過第一家原本的長上限）。
- **冷卻狀態：** 記憶體內即可（App 重啟重置沒關係），Groq／Cloudflare 每日重置、其餘每月；不確定重置時間就用 1 小時後重試。
- **斷網偵測：** 全部雲端都因網路失敗時直接跳本地，下一次先快速探測再決定要不要先試雲端，避免每次都吃逾時。
- **一致性：** 不同引擎標點與簡繁不同；既有 OpenCC 終盤與字典替換已在 STT 之後，維持不變即可統一。
- **UX 提示：** 切換時 overlay 或 History 顯示一次輕提示（「ElevenLabs 額度用完，已用 Groq」）。History 每筆記錄實際使用的 provider。

## 6. 隱私與同意

- 每家雲端獨立同意，UI 明列「音訊會送到 host X」。沿用 `data_receipt`，`service`／`host` 改為實際成功（或嘗試過）的 provider；失敗後往下時，**每個收到音訊的 provider 都要記**，不能只記最後一家。
- Gemini 免費層的資料使用條款需先查證；若會被用於改進產品，UI 必須明示，預設不開。
- local-only 模式（新安裝預設）時，整條雲端鏈封鎖，與現行一致。
- 不得有任何「同意一家就默默啟用其他家」的路徑。

## 7. 設定 UI

- 辨識服務頁：由「本地／ElevenLabs 二選一」改為**可拖曳排序的卡片列表**，每張卡片：啟用開關、key 輸入（Keychain）、同意、連線測試、狀態（正常／額度用完至 X／需要處理）。
- 內建「新手推薦」：引導流程提示 Deepgram 的免信用卡 $200 與 Groq 的每日額度（文案待查證當下條款後再寫）。
- 順序預設值見 §8；使用者可改。

## 8. 預設排序（假設，非結論）

在有真人語料實測前，下列只是起點，**不得當作準確度宣稱**：

`ElevenLabs Scribe v2` → `Deepgram Nova-3` ／ `Gemini` → `Groq whisper-large-v3` → `Cloudflare` → `local`

順序必須由實測結果取代：用 SPEC §「CJK 與 STT 評測集」的真人台灣語料（目前尚未建立），固定同一批音訊與 normalizer，比較各家 normalized CER、英文／數字／專有詞 exact-match、漏字／幻覺率、p50／p95 延遲。`say -o` 合成音只能做 regression，不能排名。

## 9. 免費額度對照（2026-10-06，均來自第三方整理，未對官方驗證）

當時的對照表沒有保留在這份文件；後來對官方頁面查證的結果見 `docs/research/stt-cloud-providers-2026-10-06.md` 與 `docs/research/stt-provider-guide-2026-12-03.md`。實作前每家需對官方文件複核：額度、重置週期、資料使用條款、是否支援繁中與中英混說、單檔長度上限。

## 10. 分階段實作（每階段可獨立合併）

| 階段 | 內容 | 風險 |
|---|---|---|
| 0 | 官方文件複核＋建真人語料評測（獨立工作，不阻擋 1–2） | 語料蒐集需使用者同意 |
| 1 | 抽象化：`stt_chain` 與逐家同意、舊設定遷移、`cloud_stt()` 15 處改為鏈查詢；**行為與現狀完全相同**（鏈只有 ElevenLabs + local） | 動 pipeline 主路徑，需完整測試 |
| 2 | 降級執行器：冷卻、逾時預算、斷網探測、History 記錄實際 provider、輕提示 | 逾時預算需實測 |
| 3 | OpenAI 相容 adapter（一次涵蓋 Groq／OpenAI／Mistral／自訂） | 低 |
| 4 | Deepgram、Gemini、Cloudflare 專屬 adapter | 各自獨立 |
| 5 | 設定 UI：可排序卡片、狀態、新手引導 | 與主線 UI 改版會衝突，需等主線穩定再 rebase |

階段 1 是關鍵：它不加任何新功能，只把單一雲端泛化，並用現有測試證明零行為變化。其餘階段在它之上才安全。

## 11. 與主線的衝突面

設計當時主線持續修改 UI（`desktop/src` 前端）、`pipeline.rs` 與 `settings.rs`。這項工作唯一必碰的是這兩個 Rust 檔與辨識服務頁；階段 1 應盡量小而集中，並頻繁 rebase main，以降低最終合併衝突。階段 5（UI）刻意放最後。

## 12. 開放問題

1. 自訂端點是否開放給所有使用者，還是藏在進階？（安全面：自訂 host 會收到音訊）
2. 即時串流（ElevenLabs Realtime、Deepgram streaming）要不要納入？本次先只做批次，與現行一致。
3. 長錄音（超過單家上限）的分段策略，各家限制不同。
4. 冷卻狀態是否持久化？傾向不持久，避免狀態錯誤比重試更糟。
