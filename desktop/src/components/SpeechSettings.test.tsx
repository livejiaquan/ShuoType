import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Status } from "../types";
import type { SttService, SttServicesView } from "./SttServices";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import SpeechSettings from "./SpeechSettings";
import { TEST_GUIDE_VIEW } from "./ProviderGuide.fixture";
afterEach(cleanup);
const status = { stt_provider: "local", model_present: true, dictation_state: "idle" } as Status;
let view: SttServicesView;
const service = (): SttService => ({ id: "elevenlabs", name: "ElevenLabs", model_label: "Scribe v2", host: "api.elevenlabs.io", enabled: false, has_key: false, consented: false, models: [], selected_model: "scribe_v2", no_verbatim: true, use_keyterms: false, health: null, health_until: null, health_retry: false, health_reason: null });
beforeEach(() => {
  view = { active: "local", services: [service()], failover_ack: true, last_error: null, ...TEST_GUIDE_VIEW };
  invoke.mockReset();
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "set_stt_service_key") view = { ...view, services: [{ ...view.services[0], has_key: true }] };
    if (cmd === "set_stt_service_consent") view = { ...view, services: [{ ...view.services[0], consented: args.consented, enabled: args.consented && view.services[0].has_key }], active: args.consented && view.services[0].has_key ? "elevenlabs" : "local" };
    if (cmd === "set_stt_service_option") view = { ...view, services: [{ ...view.services[0], [args.option]: args.value }] };
    return view;
  });
});
it("requires both a saved key and explicit audio consent before activation", async () => {
  render(<SpeechSettings status={status} refresh={vi.fn()} />);
  // 沒有金鑰與同意時開關是停用的，不能直接開啟。
  expect(((await screen.findByRole("switch", { name: "開啟 ElevenLabs" })) as HTMLInputElement).disabled).toBe(true);
  expect((screen.getByRole("switch", { name: "開啟 ElevenLabs" }) as HTMLInputElement).checked).toBe(false);
  fireEvent.change(screen.getByLabelText("ElevenLabs 金鑰"), { target: { value: "test-not-real" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await screen.findByText("已儲存於鑰匙圈");
  expect(view.services[0].consented).toBe(false);
  expect((screen.getByRole("switch", { name: "開啟 ElevenLabs" }) as HTMLInputElement).checked).toBe(false);
  fireEvent.click(screen.getByRole("switch", { name: "允許傳送音訊至 ElevenLabs" }));
  await waitFor(() => expect((screen.getByRole("switch", { name: "開啟 ElevenLabs" }) as HTMLInputElement).checked).toBe(true));
  expect(invoke).not.toHaveBeenCalledWith("check_speech_connection");
});
it("reports a key save failure and keeps the draft without claiming activation", async () => {
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (cmd, args) => { if (cmd === "set_stt_service_key") throw new Error("鑰匙圈無法寫入"); return original(cmd, args); });
  render(<SpeechSettings status={status} refresh={vi.fn()} />);
  fireEvent.change(await screen.findByLabelText("ElevenLabs 金鑰"), { target: { value: "draft-not-real" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  expect((await screen.findByRole("alert")).textContent).toContain("鑰匙圈無法寫入");
  expect((screen.getByLabelText("ElevenLabs 金鑰") as HTMLInputElement).value).toBe("draft-not-real");
  expect((screen.getByRole("switch", { name: "開啟 ElevenLabs" }) as HTMLInputElement).checked).toBe(false);
});
it("saves the filler preference without replacing a key and restores it on reload", async () => {
  view.services[0] = { ...service(), has_key: true, consented: true, enabled: true };
  const mounted = render(<SpeechSettings status={status} refresh={vi.fn()} />);
  fireEvent.click(await screen.findByRole("switch", { name: "去除口語贅詞" }));
  await waitFor(() => expect((screen.getByRole("switch", { name: "去除口語贅詞" }) as HTMLInputElement).checked).toBe(false));
  expect(invoke).toHaveBeenCalledWith("set_stt_service_option", { id: "elevenlabs", option: "no_verbatim", value: false });
  expect(invoke.mock.calls.some(([cmd]) => cmd === "set_stt_service_key")).toBe(false);
  mounted.unmount(); render(<SpeechSettings status={status} refresh={vi.fn()} />);
  expect(((await screen.findByRole("switch", { name: "去除口語贅詞" })) as HTMLInputElement).checked).toBe(false);
});
it("keeps key drafts in memory while opening other service details", async () => {
  render(<SpeechSettings status={status} refresh={vi.fn()} localDetail={<button>模型選擇</button>} />);
  fireEvent.click(await screen.findByRole("button", { name: "展開 ElevenLabs 設定" }));
  fireEvent.change(screen.getByLabelText("ElevenLabs 金鑰"), { target: { value: "draft-not-real" } });
  fireEvent.click(screen.getByRole("button", { name: "展開 本機模型設定" }));
  fireEvent.click(screen.getByRole("button", { name: "展開 ElevenLabs 設定" }));
  expect((screen.getByLabelText("ElevenLabs 金鑰") as HTMLInputElement).value).toBe("draft-not-real");
  expect(invoke.mock.calls.some(([cmd]) => cmd === "set_stt_service_key")).toBe(false);
});
it("does not activate a pending key write or allow a second mutation", async () => {
  let finish!: (v: SttServicesView) => void;
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((cmd, args) => cmd === "set_stt_service_key" ? new Promise((resolve) => { finish = resolve; }) : original(cmd, args));
  render(<SpeechSettings status={status} refresh={vi.fn()} />);
  fireEvent.change(await screen.findByLabelText("ElevenLabs 金鑰"), { target: { value: "test-not-real" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  expect((screen.getByRole("switch", { name: "開啟 ElevenLabs" }) as HTMLInputElement).checked).toBe(false);
  expect((screen.getByLabelText("ElevenLabs 金鑰") as HTMLInputElement).disabled).toBe(true);
  finish({ ...view, services: [{ ...view.services[0], has_key: true }] });
  await screen.findByText("已儲存於鑰匙圈");
});
it("uses the same service list in compact entries", async () => {
  render(<SpeechSettings status={status} refresh={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: /加入雲端服務/ }));
  expect(screen.getByRole("dialog", { name: "加入雲端服務" }).textContent).toContain("Google Gemini");
});
