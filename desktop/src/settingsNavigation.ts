export type SettingsCategory = "general" | "ai" | "privacy" | "about";
export const SETTINGS_CATEGORIES = [
  ["general", "一般"], ["ai", "辨識與 AI 整理"], ["privacy", "隱私與資料"], ["about", "關於"],
] as const;
