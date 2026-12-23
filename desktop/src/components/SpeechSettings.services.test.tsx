import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Status } from "../types";
import type { SttService, SttServicesView } from "./SttServices";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import SpeechSettings from "./SpeechSettings";
afterEach(cleanup);
const status = { stt_provider: "gemini", stt_label: "Google Gemini · Gemini 3.5 Flash-Lite", model_present: true, model_label: "Whisper", dictation_state: "idle" } as Status;
const cloud = (id: string): SttService => ({
  id, name: id === "gemini" ? "Google Gemini" : "ElevenLabs", enabled: true, has_key: true, consented: true,
  host: id === "gemini" ? "generativelanguage.googleapis.com" : "api.elevenlabs.io", model_label: id === "gemini" ? "Gemini 3.5 Flash-Lite" : "Scribe v2",
  models: [], selected_model: null, no_verbatim: id === "elevenlabs" ? true : null, use_keyterms: false,
  health: null, health_until: null, health_retry: false, health_reason: null,
});
let view: SttServicesView;
beforeEach(() => {
  view = { services: [cloud("gemini"), cloud("elevenlabs")], active: "gemini", last_error: null, failover_ack: true };
  invoke.mockReset();
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "update_stt_services") {
      view = { ...view, services: args.services.map((s: { id: string; enabled: boolean }) => ({ ...view.services.find((v) => v.id === s.id), ...s })) };
      view.active = view.services.find((s) => s.enabled)?.id ?? "local";
    }
    if (cmd === "set_stt_service_key") view = { ...view, services: view.services.map((s) => s.id === args.id ? { ...s, health: null, health_reason: null } : s) };
    return view;
  });
});
it("legacy entry reflects Gemini first and changes the actual service order", async () => {
  render(<SpeechSettings status={status} refresh={vi.fn()} />);
  const names = () => [...document.querySelectorAll(".svc-card:not(.is-local) .svc-name")].map((n) => n.textContent);
  await waitFor(() => expect(names()).toEqual(["Google Gemini", "ElevenLabs"]));
  fireEvent.keyDown(screen.getByRole("button", { name: /ElevenLabs：拖曳/ }), { key: "ArrowUp" });
  await waitFor(() => expect(names()).toEqual(["ElevenLabs", "Google Gemini"]));
  expect(invoke).toHaveBeenCalledWith("update_stt_services", { services: [{ id: "elevenlabs", enabled: true }, { id: "gemini", enabled: true }] });
  expect(invoke.mock.calls.some(([cmd]) => cmd === "save_speech_config")).toBe(false);
});
it("legacy entry replaces an Auth-paused ElevenLabs key through the health-clearing command", async () => {
  view.services[1] = { ...cloud("elevenlabs"), health: "needs_attention", health_reason: "auth" };
  render(<SpeechSettings status={status} refresh={vi.fn()} />);
  await screen.findByText("金鑰無效，更換後按測試連線");
  fireEvent.click(screen.getAllByRole("button", { name: "更換" })[1]);
  fireEvent.change(screen.getByLabelText("ElevenLabs 金鑰"), { target: { value: "replacement-not-real" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await waitFor(() => expect(screen.queryByText("金鑰無效，更換後按測試連線")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("set_stt_service_key", { id: "elevenlabs", key: "replacement-not-real" });
});
