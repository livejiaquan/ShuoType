// AI 整理的內建服務與已實測模型：設定頁與首次設定第 5 步共用這一份，不各自寫死。
// 後端沒有「提供哪些模型」的清單，只依網址主機與模型名稱套規則（polish.rs 的
// shared_key_service、output_token_cap、is_gemini_intent_preset），所以清單放在前端，
// 由 polishServices.test.ts 核對網址與後端規則對得上。
// 只列實測通過的（D18）；OpenAI 只留給舊設定，設定頁不列為新選項。

export interface AiModel { id: string; label: string }
export interface AiServicePreset {
  id: "gemini" | "openai";
  label: string;
  baseUrl: string;
  /** 選這個服務時預設的模型（`models` 的第一個）。 */
  model: string;
  /** 已實測可用的模型；其他名稱在設定頁選「自訂…」自己填。 */
  models: AiModel[];
}

const preset = (id: AiServicePreset["id"], label: string, baseUrl: string, models: AiModel[]): AiServicePreset =>
  ({ id, label, baseUrl, model: models[0].id, models });

export const GEMINI_PRESET = preset("gemini", "Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai",
  [{ id: "gemini-3.5-flash-lite", label: "Gemini 3.5 Flash-Lite" }]);
const OPENAI_PRESET = preset("openai", "OpenAI", "https://api.openai.com/v1", [{ id: "gpt-4o-mini", label: "GPT-4o mini" }]);

export const AI_SERVICE_PRESETS: readonly AiServicePreset[] = [OPENAI_PRESET, GEMINI_PRESET];

/** 這個服務已實測的模型；自訂服務沒有已知清單，回空陣列（直接填模型名稱）。 */
export function knownAiModels(serviceId: string): AiModel[] {
  return AI_SERVICE_PRESETS.find((p) => p.id === serviceId)?.models ?? [];
}
