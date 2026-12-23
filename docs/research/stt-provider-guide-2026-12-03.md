# 免費 AI 服務指南：查證表（2026-12-03）

只用官方頁面查證。下面的內容是依頁面摘要整理的，不是逐字原文。查不到官方說法的格子寫「**未查證**」，沒有用推估的數字填。App 內「加入雲端服務」面板的資料（`desktop/src-tauri/src/stt/guide.rs`）以這份為準，下次發版前重新查證並更新 `VERIFIED_ON`。

> **2026-12-06 起以下一節為準。** 下面的 12-03 表格保留當時的查證結果；其中 Groq 的額度判讀有誤，已在 12-06 更正。App 內給使用者看的文字不寫「未查證」：官方沒寫的寫「官方頁面沒寫明」（面板會略過這類句子），有數字就寫數字。

## 2026-12-06 重新查證

每一格只寫官方頁面寫的內容，附網址。網頁用抓取工具讀（摘要，不是逐字原文）；Groq 的限額表是用 `curl` 抓頁面原始碼，直接看頁面資料裡的 `freeRows`／`devRows` 兩組數字。

| 服務 | 項目 | 官方寫的內容 | 來源（2026-12-06 讀取） |
|---|---|---|---|
| Gemini | 免費額度 | 3.5 Flash-Lite、3.8 Flash 的免費層輸入、輸出都是「Free of charge」，「Used to improve our products」為 Yes | https://aistudio.google.com/docs/pricing |
| Gemini | 次數上限 | 「Rate limits depend on a variety of factors (such as your usage tier) and can be viewed in Google AI Studio」；上限以專案計，不是以金鑰計；RPD 在太平洋時間午夜重置。這兩個模型沒有公開的免費層 RPM／RPD 表 | https://aistudio.google.com/docs/rate-limits （舊網址 ai.google.dev/gemini-api/docs/rate-limits 會轉址過來） |
| Gemini | 信用卡 | 新帳號從 Free Tier 開始，Free Tier 的資格是「Active project or free trial」；Tier 1 起才要連結帳單帳戶。頁面沒逐字寫「不用信用卡」，面板寫「免費層不用綁付款方式；升級付費層才要」 | https://aistudio.google.com/docs/billing |
| Gemini | 資料用途 | 免費（Unpaid）服務的內容會用來改進產品、可能由人工審閱；付費服務不會 | https://aistudio.google.com/docs/terms |
| Gemini | 3.8 Flash 約每天 20 次 | 只有開發者論壇的使用者回報（discuss.ai.google.dev），不是官方數字，**從介面移除** | — |
| Groq | 免費額度 | Rate Limits 頁預設分頁是「Free Plan Limits」，頁面資料 `freeRows`：whisper-large-v3 與 whisper-large-v3-turbo 都是 20 RPM、2K RPD、ASH 7.2K、ASD 28.8K（每小時 2 小時、每天 8 小時音訊）。`devRows`（Developer 方案）：v3 為 300 RPM／200K RPD／ASH 200K／ASD 4M，turbo 為 400 RPM。頁面文字「the limits shown below are the base limits for the Developer plan」是指切到 Developer 分頁時的表；12-04 把整張表當成付費方案是誤讀 | https://console.groq.com/docs/rate-limits |
| Groq | 信用卡 | 免費方案要不要付款方式沒寫；升級 Developer 要提供有效的付款方式（信用卡、美國銀行帳戶或 SEPA） | https://console.groq.com/docs/billing-faqs |
| Groq | 資料用途 | 預設不保留推論內容；排除影響穩定性的錯誤或調查濫用時最多保存 30 天，可在 Data Controls 關閉；頁面沒提訓練 | https://console.groq.com/docs/your-data |
| Deepgram | 免費額度 | 「Free $200 credit」、不會過期、「No credit card is required to start」；Nova-3 預錄音訊單語 US$0.0043／分鐘、多語 US$0.0052／分鐘 | https://deepgram.com/pricing |
| Deepgram | 中文 | Nova-3 多語清單含「Chinese (Mandarin, Simplified)」`zh`；繁體 `zh-TW` 為單語 | https://developers.deepgram.com/docs/models-languages-overview |
| ElevenLabs | 免費額度 | API 定價頁常見問題：Free 含「4.5 hours of Scribe batch」與 2.5 小時即時辨識；方案頁：Free 每月 1 萬點，Starter 起才有「Commercial License」。信用卡：兩頁都沒寫 | https://elevenlabs.io/pricing/api 、https://elevenlabs.io/pricing |
| ElevenLabs | 資料用途 | 帳號 Terms and privacy → Data use 的「Improve the models for everyone」可關閉，關閉後新送出的資料不拿去訓練 | https://elevenlabs.io/docs/help-center/legal/is-my-data-used-to-improve-eleven-labs-ai-models |
| ElevenLabs | 中文 | Scribe v2 支援 90 多種語言，含 Mandarin Chinese | https://elevenlabs.io/docs/capabilities/speech-to-text |
| OpenAI | 費用 | gpt-transcribe 估計 US$0.0045／分鐘；gpt-4o-mini-transcribe US$0.003（ShuoType 已不列）；沒有免費額度 | https://developers.openai.com/api/docs/pricing |
| OpenAI | 信用卡 | 「New API accounts use prepaid billing」；設定時「Add payment details」，最少儲值 US$5 | https://help.openai.com/en/articles/8264644-setting-up-and-managing-prepaid-api-billing |
| OpenAI | 資料用途 | API 資料預設不拿去訓練；`/v1/audio/transcriptions` 濫用監控與應用狀態保留都是 None | https://developers.openai.com/api/docs/guides/your-data |
| OpenAI | 中文 | gpt-transcribe 寫支援多語音訊與 code-switching，沒列語言 | https://developers.openai.com/api/docs/models/gpt-transcribe |
| Mistral | 免費額度 | 「Free mode includes a monthly allowance for trying Vibe and Studio, but no API usage」；免費模式的金鑰回 HTTP 402（code 2314），要開 pay-as-you-go 預付或改用含 API 的方案（Pro、Education、Team） | https://docs.mistral.ai/deployment/laplateforme/tier/ |
| Mistral | 資料用途 | 方案比較表的 Model training 欄：免費方案「Opt-out available」 | https://mistral.ai/pricing |
| Mistral | 中文 | 頁面沒寫繁體或中英混說 | — |

順帶看到、不在這次範圍（沒改程式）：

- Mistral 的 `voxtral-mini-latest` 目前指向 Voxtral Mini Transcribe 2，官方標示 2026-10-31 起已停用，建議新整合改用 Voxtral Mini Transcribe 3（`voxtral-mini-transcribe-latest`，US$0.0035／分鐘，50 多種語言）。來源：https://docs.mistral.ai/models/voxtral-mini-transcribe-26-02 、https://docs.mistral.ai/models/voxtral-mini-transcribe-3-0

## 語音辨識的六家

| 服務 | 免費額度（期限） | 信用卡 | 資料會不會拿去訓練 | 中文／中英混說 | 同一把金鑰能用在 ShuoType 哪裡 | 註冊／金鑰頁 |
|---|---|---|---|---|---|---|
| Google Gemini | 免費層不收費。每分鐘、每天的次數上限沒有公開數字，要登入 AI Studio 看（[pricing](https://aistudio.google.com/docs/pricing)、[rate-limits](https://aistudio.google.com/docs/rate-limits)） | **未查證** | 免費層會拿來改進產品，可能由人工審閱；綁定付款的專案不會（[terms](https://aistudio.google.com/docs/terms)） | 官方沒寫明（**未查證**）；ShuoType 11/29 實測 29 句可用 | 語音辨識、AI 整理、翻譯、改寫（`polish::shared_key_service`） | [aistudio.google.com/apikey](https://aistudio.google.com/apikey) |
| Groq | 有 Free 方案，但**確切額度未查證**：官方限額表抓到的是 Developer 方案的數字（whisper 20 RPM、每天 2K 次、28.8K 秒音訊）（[rate-limits](https://console.groq.com/docs/rate-limits)） | **未查證**（升級 Developer 才需要付款方式，見 [billing FAQ](https://console.groq.com/docs/billing-faqs)） | 預設不保留內容，除錯用最多 30 天；頁面沒提訓練（[your-data](https://console.groq.com/docs/your-data)） | 只寫「Multilingual」（[STT](https://console.groq.com/docs/speech-to-text)）；ShuoType 實測可用 | 語音辨識；AI 整理要自己填自訂網址，不是內建 | [console.groq.com/keys](https://console.groq.com/keys) |
| Deepgram | 註冊送 US$200，不會過期；用完後 nova-3 單語每分鐘 US$0.0043、多語 US$0.0052（[pricing](https://deepgram.com/pricing)） | 不需要（[pricing](https://deepgram.com/pricing)） | 預設參加模型改進計畫；ShuoType 每次都加 `mip_opt_out=true` 退出 | nova-3 多語模式含簡體中文 `zh`，繁體 `zh-TW` 只有單語模式（[languages](https://developers.deepgram.com/docs/models-languages-overview)）；ShuoType 用多語模式後轉繁體 | 語音辨識 | console.deepgram.com/signup（**網址未開頁核對**） |
| ElevenLabs | 免費方案每月 4.5 小時批次辨識（[pricing/api](https://elevenlabs.io/pricing/api) 常見問題）。另一頁寫 1 萬點、辨識每分鐘 330 點，那是網頁版的算法；用 API 以前者為準 | **未查證** | 帳號設定可以關閉資料用於訓練；零保留只開放給企業方案 | 支援中文；中英混說官方沒寫明 | 語音辨識 | 金鑰頁 elevenlabs.io/app/settings/api-keys（**未開頁核對**；ShuoType 現在連的是 /app/developers/api-keys） |
| OpenAI | 沒有免費額度。gpt-transcribe 每分鐘 US$0.0045；gpt-4o-mini-transcribe 約 US$0.003，官方已標停用（[pricing](https://developers.openai.com/api/docs/pricing)） | **未查證** | API 預設不拿去訓練，轉錄內容不保留（[your-data](https://developers.openai.com/api/docs/guides/your-data)） | gpt-transcribe 寫明支援多語與中英混說，沒有列語言清單（[model](https://developers.openai.com/api/docs/models/gpt-transcribe)） | 語音辨識；AI 整理只留給舊設定 | [platform.openai.com/api-keys](https://platform.openai.com/api-keys) |
| Mistral | 免費模式不能用 API，要先開預付或訂閱（[tier](https://docs.mistral.ai/deployment/laplateforme/tier/)） | **未查證**（console 要登入） | 免費模式可能拿來訓練，可以關閉 | Voxtral 支援含中文的 13 種語言；繁體與中英混說**未查證** | 語音辨識 | [console.mistral.ai](https://console.mistral.ai/) |

## AI 整理、翻譯、改寫

| 服務 | 免費 | 備註 |
|---|---|---|
| Google Gemini（內建推薦） | 和辨識共用同一個免費層 | 跟辨識共用同一把金鑰；資料用途同上 |
| OpenAI（只留給舊設定） | 沒有 | 跟辨識共用同一把金鑰 |
| 自訂 OpenAI 相容網址 | 看服務商 | 例如 Groq 的對話模型（gpt-oss 有限額，見 rate-limits）；Mistral 的免費模式不能用 API |

## 已跟著修正的現有資料（2026-12-04）

- Groq 的 `free_quota` 原本寫「每天約 8 小時音訊（2026-10）」；這個數字現在掛在 Developer 方案下，已改成「有免費方案，額度在 Groq Console 查看」。（**2026-12-06 更正**：這是誤讀，那組數字就是 Free 方案，已改回具體數字，見上方「2026-12-06 重新查證」。）
- ElevenLabs 的 `free_quota` 補上「免費方案每月 4.5 小時（非商業用途）」。
- Gemini 3.8 Flash：2027-01-01 起價格調高（輸入 US$0.75 → 1.50、輸出 US$3.75 → 7.50，每百萬 token）。只影響付費層。
- OpenAI 的 gpt-4o-mini-transcribe 官方已標停用。
