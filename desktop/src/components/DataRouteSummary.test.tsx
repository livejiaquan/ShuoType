import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Status } from "../types";
const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
import DataRouteSummary from "./DataRouteSummary";
const status = { context_enabled: true, stt_provider: "elevenlabs", stt_label: "ElevenLabs · Scribe v2", model_label: "Large v3" } as Status;
afterEach(cleanup);
const services = { active: "elevenlabs", services: [{ id: "elevenlabs", name: "ElevenLabs", enabled: true, consented: true, use_keyterms: true }] };
const mockLlm = (value: unknown) => mocks.invoke.mockImplementation(async (command) => command === "get_stt_services" ? services : value);
beforeEach(() => { mocks.invoke.mockReset(); });
it("shows cloud destinations and unshared screen content independently", async () => {
  mockLlm({ provider: "custom", base_url: "https://gemini.example/v1", polish_mode: "intent", intent_consent_valid: true, cloud_consent_valid: true, local_only: false, execution_location: "cloud", destination_label: "Gemini", intent_cursor_context: false });
  render(<DataRouteSummary status={status} />);
  expect(await screen.findByText("gemini.example")).toBeTruthy();
  expect(screen.getByText("ElevenLabs")).toBeTruthy();
  expect(screen.getByText("只在這台 Mac 使用")).toBeTruthy();
});
it("distinguishes full cloud organization context from vocabulary candidates", async () => {
  mockLlm({ provider: "custom", base_url: "https://gemini.example/v1", polish_mode: "organize", organize_consent_valid: true, cloud_consent_valid: true, local_only: false, execution_location: "cloud", destination_label: "Gemini" });
  render(<DataRouteSummary status={status} />);
  expect(await screen.findByText("用於雲端整理")).toBeTruthy();
  expect(screen.queryByText("只在這台 Mac 使用")).toBeNull();
});
it("uses the expected row names", async () => {
  mockLlm({ provider: "off", polish_mode: "raw" });
  render(<DataRouteSummary status={status} />);
  await screen.findByText("已關閉");
  expect(screen.getByText("語音辨識")).toBeTruthy();
  expect(screen.getByText("畫面詞彙")).toBeTruthy();
  expect(screen.queryByText(/畫面上下文|畫面提示/)).toBeNull();
});
it("keeps unknown routes explicit when configuration cannot be loaded", async () => {
  mocks.invoke.mockRejectedValue(new Error("fixture unavailable"));
  render(<DataRouteSummary status={status} />);
  expect(await screen.findByText("無法確認")).toBeTruthy();
  expect(screen.getByText("去向尚未確認")).toBeTruthy();
  expect(screen.queryByText("只在這台 Mac 使用")).toBeNull();
});

it.each([
  ["custom","https://generativelanguage.googleapis.com/v1beta/openai","Google Gemini"],
  ["custom","https://api.openai.com/v1","OpenAI"],
  ["custom","https://custom.example:8443/v1","custom.example"],
  ["custom","https://api.deepgram.com/v1","Deepgram"],
  ["custom","https://api.groq.com/openai/v1","Groq"],
  ["apple","","Apple Intelligence（本機）"],
])("names %s %s consistently", async (provider,base_url,label) => {
  mockLlm({provider,base_url,polish_mode:"intent",effective_mode:"intent",intent_consent_valid:true,local_only:false,cloud_consent_valid:true});
  render(<DataRouteSummary status={status} />);
  expect(await screen.findByText(label)).toBeTruthy(); expect(screen.queryByText("查看處理說明")).toBeNull();
});
it("does not attribute ElevenLabs screen sharing to Gemini", async () => {
  mocks.invoke.mockImplementation(async (command) => command === "get_stt_services" ? {
    active: "gemini", services: [{ id: "gemini", name: "Google Gemini", enabled: true, consented: true, use_keyterms: null }],
  } : { provider: "off", polish_mode: "raw" });
  render(<DataRouteSummary status={{ ...status, stt_provider: "gemini", stt_label: "Google Gemini · Gemini 3.5 Flash-Lite" }} />);
  expect(await screen.findByText("只在這台 Mac 使用")).toBeTruthy();
  expect(screen.getByText("Google Gemini")).toBeTruthy();
  expect(screen.queryByText(/→ ElevenLabs/)).toBeNull();
});
it("keeps a missing audio label unknown", async () => {
  mockLlm({ provider: "off", polish_mode: "raw" });
  render(<DataRouteSummary status={{ ...status, stt_label: undefined }} />);
  await screen.findByText("已關閉");
  expect(screen.getByText("去向尚未確認")).toBeTruthy();
});

it("does not attribute screen candidate terms to non-ElevenLabs services", async () => {
  mockLlm({ provider: "off", polish_mode: "raw" });
  mocks.invoke.mockImplementation(async (command) => command === "get_stt_services"
    ? { active: "groq", services: [
      { id: "elevenlabs", name: "ElevenLabs", enabled: false, consented: true, use_keyterms: true },
      { id: "groq", name: "Groq", enabled: true, consented: true, has_key: true, use_keyterms: true }] }
    : { provider: "off", polish_mode: "raw" });
  render(<DataRouteSummary status={{ ...status, stt_provider: "groq", stt_label: "Groq · Whisper" }} />);
  expect(await screen.findByText("只在這台 Mac 使用")).toBeTruthy();
  expect(screen.queryByText(/→ Groq/)).toBeNull();
  expect(screen.queryByText(/候選/)).toBeNull();
});
it.each([["ollama", "Ollama"], ["lmstudio", "LM Studio"]])("shows the fixed local %s service instead of a leftover custom URL", async (provider, name) => {
  mockLlm({ provider, model: "qwen", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", polish_mode: "intent", intent_consent_valid: true, local_only: true, execution_location: "local_service" });
  render(<DataRouteSummary status={status} />);
  expect(await screen.findByText(`${name}（本機）`)).toBeTruthy();
  expect(screen.queryByText(/Gemini|googleapis/)).toBeNull();
});
it("keeps the home card to the primary service", async () => {
  mockLlm({ provider: "off", polish_mode: "raw" });
  const withFallbacks = { ...status, stt_fallbacks: ["Google Gemini", "Groq", "Deepgram", "本機"] } as Status;
  render(<DataRouteSummary status={withFallbacks} />);
  await screen.findByText("已關閉");
  expect(screen.getByText("ElevenLabs")).toBeTruthy();
  expect(screen.queryByText(/失敗時可能改用/)).toBeNull();
});
it("says a switched-off feature is off instead of a bare 不使用", async () => {
  mockLlm({ provider: "off", polish_mode: "raw" });
  render(<DataRouteSummary status={{ ...status, context_enabled: false }} />);
  await waitFor(() => expect(screen.getAllByText("已關閉")).toHaveLength(2));
  expect(screen.queryByText("不使用")).toBeNull();
  expect(screen.queryByText("未讀取畫面")).toBeNull();
});
it("names paused cloud services that may receive audio once they recover", async () => {
  mockLlm({ provider: "off", polish_mode: "raw" });
  // 雲端兩家都在暫停、這次先走本機：不可以只寫本機，要說明暫停結束後可能送到哪裡。
  const paused = { ...status, stt_provider: "elevenlabs", stt_label: "本機 · Large v3", stt_effective_route: "local", stt_fallbacks: [], stt_cloud_allowed: ["ElevenLabs", "Groq"] } as Status;
  const view = render(<DataRouteSummary status={paused} />);
  expect(await screen.findByText("暫停中，恢復後可能使用 ElevenLabs、Groq")).toBeTruthy();
  view.unmount();
  render(<DataRouteSummary status={{ ...paused, stt_cloud_allowed: [] }} />);
  await screen.findByText("已關閉");
  expect(screen.queryByText(/暫停中/)).toBeNull();
});
