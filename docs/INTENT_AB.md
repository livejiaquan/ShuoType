# 意圖整理文字 A/B

此工具不接正式 pipeline、不改預設模式、不擷取 Context、不錄音、不貼上、不下載模型，也不讀取 config；只有 `--providers gemini` 會讀鑰匙圈裡的 Gemini 金鑰。比較 CLEAN（App 的 CLEAN prompt＋guard）、natural-v1（後端 NATURAL 模式的 prompt＋guard）與 intent（App 目前的整理 prompt，經與 App 相同的 intent 防護；錨點另外只回報。報告欄名仍寫 intent-v1）。三種模式都直接呼叫 `polish.rs` 的實作，評測不另存一份 prompt 或防護；NATURAL 是後端保留的舊模式，介面沒有選擇入口。可用 `--modes intent` 只跑指定模式。

三種模式的請求都走 App 的同一條路（`Polisher::generate_candidate`）：prompt 相同（intent 的 `app_category` 固定 `neutral`、不帶游標前文），Gemini preset 一樣用 `{text}` JSON schema 與依模型的推理等級，等候上限也與 App 相同。2026-12-05 以前的評測 intent 用的是另一份 prompt、沒有結構化輸出且只等 5 秒，舊結果與新結果不能直接比較。

在 `desktop/src-tauri/` 執行合成案例：

```bash
cargo run --example intent_ab -- --input ../tests/eval/intent_cases.json --providers apple,builtin
```

Apple Intelligence 不可用、builtin 的 Qwen3 4B 不存在或驗證失敗時會略過；原因寫在本機報告中，不會下載。stdout 只印案例、provider、結果、成功、fallback、略過與錯誤計數；錯誤不回顯輸入或 provider body。Metal 模型退出前會卸載。

輸入為 JSON array，每項有 `id`、`raw`，可另加 `must_keep`、`expected` 字串陣列。`must_keep` 是逐項包含檢查（英文 token 大小寫敏感、完整 token 比對），`expected` 是忽略空白的逐項包含檢查；兩者都是全部必須命中，不是替代答案。尚未生成或 provider 錯誤的列不給分；fallback 的分數針對實際退回文字，同時可展開 guard 前的 candidate。fixture 分數不等於真人品質驗收。

`--from-history N` 只讀取 `~/.shuotype/history.jsonl` 最近 N 筆合格 raw（少於 8 字、格式不符或沒有 raw 的筆數略過），不讀 final，也不改寫 history。它會把 raw 與候選寫入評測檔；因此只應在明確願意持久保存這些文字時自行執行。

`--providers openai` 必須同時帶 `--allow-cloud`，並自行提供 `SHUOTYPE_AB_BASE_URL`（含 `/v1`）、`SHUOTYPE_AB_MODEL`、`SHUOTYPE_AB_API_KEY`。工具只送 raw transcript，沒有音訊、Context 或畫面內容。未同意時在讀取輸入與呼叫 provider 前拒絕；缺環境變數則略過。這可能使用帳戶額度，開發驗證不執行此路徑。

`--providers gemini` 同樣必須帶 `--allow-cloud`，固定用 `gemini-3.5-flash-lite`，金鑰經 App 的鑰匙圈程式讀取語音辨識的 Gemini 金鑰（可能跳出授權視窗，要在自己的終端機執行）；沒有金鑰則略過。免費層每分鐘次數有限，連續評估可加 `--delay-ms 5000` 在請求之間等待。

預設輸出 `~/.shuotype/eval/<UTC timestamp>-<pid>/report.html` 與 `results.jsonl`。目錄 0700、檔案 0600，拒絕覆寫；HTML 無外部資源與腳本，資料一律 escape。報告並排三種模式、標示增刪錨點、guard／略過原因、延遲與分數。軟性錨點重用既有數字／否定／相對日期抽取，另記星期及大小寫敏感的 Latin token；固定日期（YYYY-MM-DD、YYYY/MM/DD、YYYY.MM.DD）也會另外標為日期錨點。抽取是啟發式（例如中文數字可能出現在一般字詞中），不能作語意等價證明。

寫不進家目錄的環境可加 `--output-root /private/tmp/shuotype-intent-eval`，僅改評測檔的根目錄，仍使用相同權限與時間戳子目錄。不要將真實轉錄存進 repo 或公開報告；評測檔可在檢視後自行刪除。
