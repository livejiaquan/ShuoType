import { expect, it } from "vitest";
import type { Status } from "./types";
import { dictationReadiness, inputDeviceState, pausedCloudServices, practiceRouteNote, speechFallbackText } from "./speechRoute";

const base = { input_devices: ["MacBook Air Microphone"], default_input: "MacBook Air Microphone" } as unknown as Status;

it("tells which device is really used when the pinned microphone is not connected", () => {
  expect(inputDeviceState({ ...base, input_device: null })).toEqual({ missing: null, unavailable: false, note: "跟隨系統預設，目前是 MacBook Air Microphone。" });
  expect(inputDeviceState({ ...base, input_device: "MacBook Air Microphone" }).note).toBe("已指定，不隨系統預設切換。");
  expect(inputDeviceState({ ...base, input_device: "Wireless Mic Rx" })).toEqual({
    missing: "Wireless Mic Rx",
    unavailable: false,
    note: "指定的 Wireless Mic Rx 沒有連接，目前改用系統預設（MacBook Air Microphone）。",
  });
});

it("lists every service that may take over after the first one fails", () => {
  expect(speechFallbackText({ ...base, stt_fallbacks: ["Google Gemini", "Groq", "Deepgram", "本機"] })).toBe("失敗時可能改用 Google Gemini、Groq、Deepgram、本機");
  expect(speechFallbackText({ ...base, stt_fallbacks: [] })).toBeNull();
  expect(speechFallbackText(base)).toBeNull();
});

it("says where practice audio and text go before the user speaks", () => {
  expect(practiceRouteNote({ ...base, stt_provider: "local", stt_label: "本機 · Large v3 Turbo" })).toBe("這段練習的聲音只在這台 Mac 上辨識，不會送出。");
  expect(practiceRouteNote({ ...base, stt_provider: "elevenlabs", stt_label: "ElevenLabs · Scribe v2", stt_fallbacks: ["Groq", "本機"] }))
    .toBe("這段練習的聲音會送到 ElevenLabs 辨識，失敗時可能改用 Groq、本機。");
  expect(practiceRouteNote({ ...base, stt_provider: "groq", stt_label: "Groq · Whisper large-v3", stt_fallbacks: [], effective_mode: "intent", execution_location: "cloud", endpoint_origin: "https://generativelanguage.googleapis.com" }))
    .toBe("這段練習的聲音會送到 Groq 辨識；辨識出的文字會再送到 Google Gemini 整理。");
  // 整理沒有可用服務（execution_location none）時，不宣稱會整理。
  expect(practiceRouteNote({ ...base, stt_provider: "local", stt_label: "本機 · Small", effective_mode: "intent", execution_location: "none" }))
    .toBe("這段練習的聲音只在這台 Mac 上辨識，不會送出。");
});

it("does not claim a system default fallback when there is no microphone at all", () => {
  const none = { ...base, default_input: null, input_devices: [] } as unknown as Status;
  expect(inputDeviceState({ ...none, input_device: "Wireless Mic Rx" })).toEqual({
    missing: "Wireless Mic Rx",
    unavailable: true,
    note: "指定的 Wireless Mic Rx 沒有連接，也沒有其他可用的麥克風。",
  });
  expect(inputDeviceState({ ...none, input_device: null })).toEqual({
    missing: null,
    unavailable: true,
    note: "沒有偵測到可用的麥克風，請接上或在系統設定選擇輸入裝置。",
  });
  // 指定的裝置在、系統預設不在：照樣能錄。
  expect(inputDeviceState({ ...base, default_input: null, input_device: "MacBook Air Microphone" }).unavailable).toBe(false);
});

it("only promises practice audio stays local when no consented cloud service is merely paused", () => {
  // 路線看結構化欄位：標籤文字改寫（不以「本機」開頭）也不影響資料去向的說明。
  const local = { ...base, stt_provider: "gemini", stt_effective_route: "local", stt_label: "這台 Mac · Large v3 Turbo", stt_fallbacks: [] } as unknown as Status;
  expect(practiceRouteNote({ ...local, stt_cloud_allowed: [] })).toBe("這段練習的聲音只在這台 Mac 上辨識，不會送出。");
  expect(practiceRouteNote({ ...local, stt_cloud_allowed: ["Google Gemini", "Groq"] }))
    .toBe("這段練習目前在這台 Mac 上辨識；Google Gemini、Groq 恢復後可能改送到那裡。");
  expect(practiceRouteNote({ ...local, stt_cloud_allowed: ["Google Gemini"] }).includes("不會送出")).toBe(false);
  expect(speechFallbackText({ ...local, stt_cloud_allowed: ["Google Gemini"] })).toBe("暫停中，恢復後可能使用 Google Gemini");
  // 走雲端時清單已在 stt_fallbacks 揭露，不再另列暫停。
  expect(pausedCloudServices({ ...base, stt_provider: "groq", stt_label: "Groq · Whisper", stt_cloud_allowed: ["Groq"] } as unknown as Status)).toEqual([]);
});

it("names OpenAI Codex for existing Codex users without promising the text is always sent", () => {
  // 後端沒有可用的校字候選詞時不啟動 Codex（polish.rs：codex_payload_started=false），所以只能說「才可能送」。
  const note = practiceRouteNote({ ...base, stt_provider: "local", stt_label: "本機 · Small", effective_mode: "correct", execution_location: "cloud", llm_provider: "codex", endpoint_origin: null } as unknown as Status);
  expect(note).toBe("這段練習的聲音只在這台 Mac 上辨識，不會送出；有可用的校字候選詞時，辨識出的文字才可能送到 OpenAI Codex。");
  expect(note.includes("會再送到")).toBe(false);
});

it("shares one readiness check (and colour) between Home and the sidebar", () => {
  const ready = { ...base, input_device: null, setup_completed: true, accessibility: true, hotkey_active: true, stt_ready: true, dictation_state: "idle" } as unknown as Status;
  expect(dictationReadiness(ready)).toEqual({ ready: true, busy: false, color: "var(--green)", title: "可以開始聽寫", detail: "" });
  expect(dictationReadiness({ ...ready, default_input: null, input_devices: [] })).toEqual({ ready: false, busy: false, color: "var(--amber)", title: "尚未就緒", detail: "沒有可用的麥克風。" });
  expect(dictationReadiness({ ...ready, dictation_state: "recording" }).color).toBe("var(--red)");
  expect(dictationReadiness({ ...ready, dictation_state: "processing" }).color).toBe("var(--accent)");
});
