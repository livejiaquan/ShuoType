# 雲端 STT 供應商資料整理（2026-10-06）

用途：`docs/STT_PROVIDER_CHAIN.md` 的事實依據。只整理資料，未做任何實作，未做準確度實測。
資料來源：各家官方頁面；欄位是從頁面摘要整理的，不是逐字抄錄。**標記說明：** ✅ 官方頁面明載　⚠️ 官方頁面沒寫、數字來自第三方　❓ 沒查到。
頁面會變動；官方價格頁摘要偶爾漏欄位，實作前仍需人工打開頁面複核一次。

## 1. 總表

| 服務 | 免費額度 | 重置 | 免信用卡 | 繁中 zh-TW | 中英混說 | 偏置詞彙 | 單檔上限 |
|---|---|---|---|---|---|---|---|
| **Groq** | 28,800 音訊秒/天、7,200 秒/時、2,000 次/天、20 次/分 ✅ | 每日 | ❓ | Whisper 系，多語 ✅；zh-TW 沒單獨列 | Whisper 自動 | `prompt` ≤224 token ✅ | 免費 25MB、Dev 100MB ✅ |
| **Cloudflare Workers AI** | 10,000 neurons/天（≈214 分鐘/天；46.63 neurons/分）✅ | 每日 00:00 UTC ✅ | ❓ | Whisper 系 | Whisper 自動 | `initial_prompt` ✅ | 未載明 ❓ |
| **Gemini API** | 免費層音訊輸入「Free of charge」✅；實際 RPM/RPD 要登入 AI Studio 才看得到 ❌ | — | ❓ | 通用多模態，非專用 STT | 通用 | 靠 prompt | 內嵌 20MB、Files API 另計；單次 9.5 小時 ✅ |
| **Deepgram** | $200 一次性，免信用卡 ✅；是否過期頁面未寫（第三方說不過期）⚠️ | 不重置 | ✅ | Nova-3 支援 `zh-TW`／`zh-Hant` ✅ | `multi` 清單**不含中文** ✅ | keyterm ✅（機制未細查） | ❓ |
| **ElevenLabs Scribe** | 免費層每月額度官方頁沒寫 ❌；1 萬 credits 來自第三方 ⚠️ | 每月 | ❓ | 自動辨識語言 ✅ | 自動 | `keyterms` ≤1000 項、每項 <50 字元、≤5 字 ✅ | 直傳 <5GB ✅ |
| **Speechmatics** | **$100 credits，免信用卡** ✅（與上輪「每月數小時」不符，以官方為準） | 看似一次性 ❓ | ✅ | ❓ | ❓ | ❓ | ❓ |
| **AssemblyAI** | $50 註冊贈點，免信用卡 ✅ | 一次性（頁面未明說）⚠️ | ✅ | 頁面未提中文 ❓ | ❓ | ❓ | ❓ |
| **Azure AI Speech F0** | 即時標準轉錄 5 小時/月；批次不支援 ✅ | 每月 | ❌ 要 Azure 帳號 | `zh-TW` 支援即時與 fast transcription ✅ | zh-CN／en-US 混說文件**未提** ✅ | ❓ | ❓ |
| **Gladia** | €50 一次性，不續 ✅ | 不重置 | ❓ | ❓ | ❓ | ❓ | ❓ |
| **Mistral Voxtral** | **無免費層**（價格頁未載明）❓ | — | — | 13 語含中文 ✅ | ❓ | context biasing ✅ | 單次最長 3 小時 ✅ |
| **OpenAI** | **音訊轉錄無免費層** ✅ | — | — | ✅ 多語 | Whisper 自動 | `prompt` | 25MB（慣例，未重查）⚠️ |

## 2. 付費價格（備援成本）

| 服務 | 模型 | 價格 |
|---|---|---|
| Groq | whisper-large-v3-turbo | $0.04/小時 ✅ |
| Groq | whisper-large-v3 | $0.111/小時 ✅（官方標示較準確）|
| Cloudflare | whisper-large-v3-turbo | $0.000513/分鐘 ✅ |
| Deepgram | Nova-3 單語預錄 | $0.0043/分鐘 ✅ |
| ElevenLabs | Scribe v2 | $0.22/小時；即時 $0.39/小時 ✅ |
| AssemblyAI | Universal-3.5 Pro / Universal-2 | $0.21 / $0.15 每小時 ✅ |
| Speechmatics | Standard / Enhanced / Melia 1 | $0.23 / $0.38 / $0.12 每小時 ✅ |
| OpenAI | gpt-4o-mini-transcribe / gpt-transcribe / gpt-4o-transcribe / whisper | $0.003 / $0.0045 / $0.006 / $0.006 每分鐘 ✅ |
| Gemini | 付費層音訊 | Flash 系約 $0.75–1.00 / 1M token；音訊 32 token/秒 ✅ |
| Mistral | Voxtral Mini Transcribe V2 | 官方價格頁抓不到每分鐘價（只寫「speech models 以分鐘計價」）；第三方稱約 $0.001/分鐘 ⚠️ |

## 3. 隱私與資料使用

| 服務 | 結論 | 狀態 |
|---|---|---|
| **Gemini 免費層** | 內容可能用於改進 Google 產品，**可能被人工審查**（已與帳號脫鉤）；官方明寫「不要提交敏感、機密或個人資訊」。付費層不用於改進產品 | ✅ 官方條款 |
| **Groq** | 預設**不保留**推論請求的輸入輸出（含音訊轉錄）；僅在排除故障或調查濫用時暫存，**最長 30 天**。所有客戶（含免費）可在 Data Controls 開啟 ZDR（零保留）。官方 your-data 頁**未明載訓練用途**，也未區分免費／付費；「不用於訓練」的說法目前只見於第三方整理，DPA 全文（直連 404）未讀到 | ✅ 保留與 ZDR（官方 your-data 頁）／⚠️ 不訓練（第三方）／❓ DPA 原文 |
| **Mistral** | 免費（Studio）方案：輸入輸出**預設可能用於訓練**，可隨時退出；付費 Pay-as-you-go：使用者可退出。保留期限與 ZDR 啟用方式該頁未寫 | ✅ 官方 help center／❓ 保留天數 |
| ElevenLabs | 預設有 logging；零保留（`enable_logging=false`）**僅限企業客戶** | ✅ |
| 其餘（Deepgram、Cloudflare、Speechmatics、AssemblyAI、Azure、Mistral、OpenAI、Gladia） | 本輪未查資料使用條款 | ❓ |

**對 ShuoType 的意義：** Gemini 免費層與 ShuoType 的隱私定位直接衝突。若納入，必須預設關閉、同意畫面明講「可能被 Google 人工審閱」，且建議引導使用者改用付費層 key。

## 3.1 透明揭露（產品面原則，依你的決定）

方向：不替使用者禁止，而是**讓使用者看得到、自己選**。每家雲端卡片在同意畫面揭露同一組欄位，沒有查證的就誠實顯示「未確認」：

| 揭露欄位 | 例 |
|---|---|
| 音訊送往的 host | `api.groq.com` |
| 第三方是否可能保留 | Groq：預設不保留，故障排除最長 30 天，可開 ZDR |
| 第三方是否可能用於訓練／人工審閱 | Gemini 免費層：是，可能人工審閱；Mistral 免費層：預設可能，可退出；Groq：官方頁未明載 |
| 你可做的事 | 開 ZDR、改付費層、退出訓練、或改用本地 |
| 資料狀態 | ✅ 官方明載／⚠️ 第三方／❓ 未確認，附日期與來源連結 |

這與 ShuoType 現有 `data_receipt` 一脈相承，也直接回答使用者最在意的問題：資料有沒有被第三方收集。揭露內容必須有日期，條款會變；任何「不訓練」的說法只有在官方原文確認後才能寫成肯定句，否則只能標「未確認」。

## 4. 技術介面（adapter 需要的資訊）

| 服務 | 端點 | 認證 | 音訊傳法 | 備註 |
|---|---|---|---|---|
| Groq | `POST https://api.groq.com/openai/v1/audio/transcriptions` ✅ | Bearer | multipart，OpenAI 相容 | 支援 flac/mp3/mp4/mpeg/mpga/m4a/ogg/wav/webm；最少計費 10 秒 ✅ |
| OpenAI | `/v1/audio/transcriptions` | Bearer | multipart | 同上格式 |
| Mistral | `POST https://api.mistral.ai/v1/audio/transcriptions`（另有串流 `#stream`）✅ | `Authorization: Bearer` | multipart `file`；亦可 `file_id`／`file_url` ✅ | `model=voxtral-mini-latest`；欄位 `language`、`diarize`、`temperature`、`timestamp_granularities`、`context_bias`（≤100 詞）；回傳 `text`、`language`、`segments`、`usage.prompt_audio_seconds` ✅。`context_bias` **針對英文最佳化，其他語言為實驗性** ✅。檔案大小與支援格式官方頁未載明 ❓ |
| Cloudflare | `POST https://api.cloudflare.com/client/v4/accounts/{account_id}/ai/run/@cf/openai/whisper-large-v3-turbo` ✅ | Bearer token；**還需要 account_id** ✅ | 官方 schema 為「0–255 整數陣列」，非 base64 ✅ | 與 OpenAI 格式不同，要專屬 adapter；回傳含 `text` 與 VTT segments |
| ElevenLabs | `POST https://api.elevenlabs.io/v1/speech-to-text`，`model_id=scribe_v2` ✅ | `xi-api-key` | multipart | 已有現成實作 |
| Gemini | 通用 generateContent，音訊 inline ≤20MB 或 Files API ✅ | API key | base64 inline | 官方文件建議專用 STT 用 Google Cloud STT；Gemini 轉錄走結構化輸出 |
| Deepgram / Speechmatics / AssemblyAI / Azure / Gladia | 本輪未抓 | — | — | 實作前再查 |

## 5. 對繁中與中英混說的關鍵發現

1. **Deepgram 的 `multi`（code-switching）語言清單不含中文**，即使 Nova-3 單獨支援 `zh-TW`。ShuoType 使用者常中英混說，這可能讓它在核心場景不適合，需實測。
2. **Azure 支援 `zh-TW`，但官方文件沒提中英混說。** 同樣要實測。
3. **AssemblyAI 價格頁沒提中文**，不能假設支援，先排除或另查。
4. **Whisper 系（Groq、Cloudflare）與 ElevenLabs 都是自動語言偵測**，對混說較友善，但「友善」不等於準確，須語料驗證。
5. Groq 的 `whisper-large-v3` 官方標示為「higher accuracy」、turbo 為「faster, lower cost」。準確度優先時應選前者；免費額度對兩者相同（28.8K 秒/天）。

## 6. 與上輪對話數字的差異（已更正）

| 項目 | 上輪說法 | 官方查證 |
|---|---|---|
| Speechmatics | 每月約 4–8 小時 | **$100 credits，免信用卡**（頁面） |
| Gemini 免費層 | 「看起來可以」 | 免費、但**資料用於改進產品並可能人工審查** |
| Cloudflare | 約 215 分鐘/天 | 一致（46.63 neurons/分、重置 00:00 UTC），且為**硬上限，超過直接報錯** |
| Deepgram | $200 不過期 | 官方頁沒寫過期；不過期說法來自第三方 |
| ElevenLabs 免費 | 1 萬 credits/月 | 官方頁面抓不到；第三方說法，且 help center 頁 403 |
| OpenAI | 無固定免費層 | 一致，官方確認音訊轉錄無免費層 |

## 7. 尚未解決（實作前必須補）

1. ElevenLabs 免費層實際額度與是否可用 API（你的帳號後台可直接看，最準）。
2. Gemini 免費層實際 RPM／RPD，需登入 AI Studio 查（官方文件不公開數字）。
3. ~~Groq DPA~~ 已補：保留與 ZDR 已確認；「不訓練」僅第三方佐證，DPA 全文連結 404，仍待原文。
4. 各家帳號是否要信用卡、是否要地區限制。
5. Deepgram、Speechmatics、AssemblyAI、Azure、Gladia 的端點與參數細節；Mistral 端點已補，但檔案大小上限、支援格式、免費層與每分鐘價仍缺。
6. **真人語料實測**：以上全是文件宣稱，沒有任何準確度證據。準確度排序必須靠實測決定。

## 8. 來源（官方）

- Groq：https://console.groq.com/docs/rate-limits ／ https://console.groq.com/docs/speech-to-text ／ https://groq.com/privacy-policy
- Gemini：https://ai.google.dev/gemini-api/docs/pricing ／ /rate-limits ／ /audio ／ https://ai.google.dev/gemini-api/terms
- Cloudflare：https://developers.cloudflare.com/workers-ai/platform/pricing/ ／ /models/whisper-large-v3-turbo/ ／ https://developers.cloudflare.com/api/resources/ai/methods/run/
- Deepgram：https://deepgram.com/pricing ／ https://developers.deepgram.com/docs/models-languages-overview
- ElevenLabs：https://elevenlabs.io/pricing/api ／ https://elevenlabs.io/docs/api-reference/speech-to-text/convert
- AssemblyAI：https://www.assemblyai.com/pricing
- Speechmatics：https://www.speechmatics.com/pricing
- Azure：https://azure.microsoft.com/en-us/pricing/details/cognitive-services/speech-services/ ／ https://learn.microsoft.com/en-us/azure/ai-services/speech-service/language-support
- Gladia：https://docs.gladia.io/chapters/limits-and-specifications/
- Mistral：https://docs.mistral.ai/capabilities/audio_transcription
- OpenAI：https://developers.openai.com/api/docs/pricing
