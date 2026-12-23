/** 與後端 ProviderId 的固定端點一致的顯示名稱與網域；只列雲端服務。 */
export const CLOUD_STT: Record<string, { name: string; host: string }> = {
  elevenlabs: { name: "ElevenLabs", host: "api.elevenlabs.io" },
  gemini: { name: "Google Gemini", host: "generativelanguage.googleapis.com" },
  groq: { name: "Groq", host: "api.groq.com" },
  deepgram: { name: "Deepgram", host: "api.deepgram.com" },
  openai: { name: "OpenAI", host: "api.openai.com" },
  mistral: { name: "Mistral", host: "api.mistral.ai" },
};
/** 依網域找服務顯示名稱；不認得回 undefined。 */
export const cloudSttNameByHost = (host: string) => Object.values(CLOUD_STT).find((s) => s.host === host)?.name;
