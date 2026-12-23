import type { GuideEntry } from "./ProviderGuide";

/** 測試用的面板資料（實際內容在後端 stt/guide.rs）。 */
const row = (label: string, value: string, warn = false) => ({ label, value, warn });
export const TEST_GUIDE: GuideEntry[] = [
  { id: "gemini", name: "Google Gemini", free: true, summary: "次數上限依 Google 帳號而定", shared: "同一把金鑰也能用在 AI 整理、翻譯、改寫",
    rows: [row("免費額度", "免費層不收費"), row("信用卡", "官方頁面沒寫明"), row("資料用途", "免費層的內容可能拿來改進 Google 產品", true), row("中文", "官方頁面沒寫明；ShuoType 實測可用")],
    sources: ["Gemini API 定價", "使用條款"] },
  { id: "groq", name: "Groq", free: true, summary: "每天最多 8 小時音訊、2,000 次", shared: null,
    rows: [row("免費額度", "每天 2,000 次"), row("信用卡", "免費方案官方頁面沒寫明；升級才要綁付款方式"), row("資料用途", "預設不保留內容"), row("中文", "ShuoType 實測可用")], sources: ["Rate limits"] },
  { id: "deepgram", name: "Deepgram", free: true, summary: "註冊送 US$200，不會過期、不用信用卡", shared: null,
    rows: [row("免費額度", "一次性 US$200"), row("信用卡", "不需要"), row("資料用途", "ShuoType 已要求不參加"), row("中文", "多語模式含中文")], sources: ["Deepgram 定價"] },
  { id: "elevenlabs", name: "ElevenLabs", free: true, summary: "每月 4.5 小時，限非商業用途", shared: null,
    rows: [row("免費額度", "每月 4.5 小時"), row("信用卡", "官方頁面沒寫明"), row("資料用途", "可在帳號設定關閉"), row("中文", "支援中文")], sources: ["API 定價"] },
  { id: "openai", name: "OpenAI", free: false, summary: "每分鐘約 US$0.0045 · ShuoType 尚未實測", shared: null,
    rows: [row("免費額度", "沒有"), row("信用卡", "官方頁面沒寫明"), row("資料用途", "預設不拿去訓練"), row("中文", "支援多語")], sources: ["API 定價"] },
  { id: "mistral", name: "Mistral", free: false, summary: "要先儲值才能用 API · ShuoType 尚未實測", shared: null,
    rows: [row("免費額度", "沒有"), row("信用卡", "官方頁面沒寫明"), row("資料用途", "可能拿來訓練", true), row("中文", "支援中文")], sources: ["方案與限制"] },
];
export const TEST_GUIDE_VIEW = { guide: TEST_GUIDE, guide_verified_on: "2026-12-03" };
