import { expect, it } from "vitest";
import { retryDisclosure } from "./retryDisclosure";

it.each([
  ["groq", "Groq", "api.groq.com"],
  ["deepgram", "Deepgram", "api.deepgram.com"],
  ["openai", "OpenAI", "api.openai.com"],
  ["mistral", "Mistral", "api.mistral.ai"],
  ["gemini", "Google Gemini", "generativelanguage.googleapis.com"],
  ["elevenlabs", "ElevenLabs", "api.elevenlabs.io"],
])("names %s and its endpoint in the retry disclosure", (id, name, host) => {
  const d = retryDisclosure(id);
  expect(d.allowed).toBe(true);
  expect(d.name).toBe(name);
  expect(d.text).toContain(host);
});
it("refuses unknown providers", () => { expect(retryDisclosure("nope").allowed).toBe(false); });
