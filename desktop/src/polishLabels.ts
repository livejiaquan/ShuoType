import type { PolishMode } from "./types";
import { CLOUD_STT, cloudSttNameByHost } from "./components/sttProviders";

// 整理模式與服務的顯示名稱：設定、歷史與回報問題共用。
export const MODE_NAMES: Record<PolishMode, string> = { raw: "不整理", clean: "AI 整理", natural: "AI 整理", organize: "AI 整理", correct: "AI 整理", intent: "AI 整理" };

export const PROVIDER_LABEL: Record<string, string> = {
  apple: "Apple Intelligence",
  builtin: "ShuoType 內建模型",
  ollama: "Ollama",
  lmstudio: "LM Studio",
  custom: "自訂服務（OpenAI 相容）",
  codex: "OpenAI Codex",
};

/** 自訂端點其實是 Gemini、OpenAI 等已知服務時，用網域認出名稱；認不得回 undefined。 */
export const knownCustomService = (provider: string | undefined, host: string | null | undefined) =>
  provider === "custom" && host ? cloudSttNameByHost(host) : undefined;

/** 歷史保留期限：設定與歷史頁共用。 */
export const RETENTION_NAMES: Record<string, string> = { forever: "永久", "30d": "30 天", "7d": "7 天", "24h": "24 小時" };

/** 語音辨識服務的顯示名稱（含本機）。 */
export const STT_PROVIDER_NAME: Record<string, string> = {
  local: "本機",
  ...Object.fromEntries(Object.entries(CLOUD_STT).map(([id, service]) => [id, service.name])),
};
