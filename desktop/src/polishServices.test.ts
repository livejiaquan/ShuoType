import { describe, expect, it } from "vitest";
import polishRs from "../src-tauri/src/polish.rs?raw";
import { AI_SERVICE_PRESETS, GEMINI_PRESET, knownAiModels } from "./polishServices";

/** 後端 `shared_key_service` 認得的主機與服務（決定金鑰共用、輸出上限與推理參數）。 */
function backendSharedKeyHosts(): Record<string, string> {
  const body = polishRs.split("pub fn shared_key_service")[1].split("\n}\n")[0];
  return Object.fromEntries([...body.matchAll(/"([\w.-]+)" => Some\(ProviderId::(\w+)\)/g)].map((m) => [m[1], m[2].toLowerCase()]));
}

describe("AI 整理的內建服務清單", () => {
  it("每個內建服務的網址都對到後端有專屬處理的那一家", () => {
    // 後端依網址主機決定共用哪把金鑰、輸出上限與推理參數；清單的網址不能跟後端對不上。
    const hosts = backendSharedKeyHosts();
    expect(Object.keys(hosts).length).toBeGreaterThan(0);
    for (const preset of AI_SERVICE_PRESETS) {
      const url = new URL(preset.baseUrl);
      expect(url.protocol).toBe("https:");
      expect(hosts[url.host]).toBe(preset.id);
    }
  });

  it("選服務時的預設模型就是清單第一個已實測模型", () => {
    for (const preset of AI_SERVICE_PRESETS) {
      expect(preset.models.length).toBeGreaterThan(0);
      expect(preset.model).toBe(preset.models[0].id);
      expect(knownAiModels(preset.id)).toBe(preset.models);
    }
    // Gemini 的結構化輸出只套在 gemini- 開頭的模型（polish::is_gemini_intent_preset）。
    expect(GEMINI_PRESET.models.every((m) => m.id.startsWith("gemini-"))).toBe(true);
    expect(polishRs).toContain('model.trim().starts_with("gemini-")');
  });

  it("只列 D18 實測通過的模型，其他服務沒有內建清單", () => {
    expect(AI_SERVICE_PRESETS.map((p) => [p.id, p.models.map((m) => m.id)])).toEqual([
      ["openai", ["gpt-4o-mini"]],
      ["gemini", ["gemini-3.5-flash-lite"]],
    ]);
    expect(knownAiModels("custom")).toEqual([]);
    expect(knownAiModels("")).toEqual([]);
  });
});
