import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Status } from "../types";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import LocalModelSetup from "./LocalModelSetup";
afterEach(cleanup);
const model = { id: "small", label: "Small", desc: "輕量模型", size_mb: 465, recommended: true, available: true, preview: false, downloaded: false, active: false, downloading: false };
const status = { dictation_state: "idle", model_present: false, stt_provider: "local" } as Status;
beforeEach(() => { invoke.mockReset(); invoke.mockImplementation(async (command) => command === "list_models" ? [model] : null); });
it("waits for consent before downloading the recommendation", async () => {
  render(<LocalModelSetup status={status} progress={null} refresh={vi.fn()} onDownloadStart={vi.fn()} />);
  const download = await screen.findByRole("button", { name: "下載並使用" });
  expect(invoke.mock.calls.every(([command]) => command === "list_models")).toBe(true);
  fireEvent.click(download);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("download_model", { id: "small", activate: true }));
  expect(screen.getByRole("progressbar", { name: "下載 Small" })).toBeTruthy();
});
it("keeps the model choice and allows retry after a failed start", async () => {
  invoke.mockImplementation(async (command) => { if (command === "download_model") throw new Error("網路中斷"); return command === "list_models" ? [model] : null; });
  render(<LocalModelSetup status={status} progress={null} refresh={vi.fn()} onDownloadStart={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "下載並使用" }));
  await screen.findByRole("alert");
  expect((screen.getByRole("button", { name: "下載並使用" }) as HTMLButtonElement).disabled).toBe(false);
});
it.each(["elevenlabs", "gemini", "groq", "deepgram", "openai", "mistral"])("prepares the local fallback while %s is the saved provider", async (provider) => {
  render(<LocalModelSetup status={{ ...status, stt_provider: provider } as Status} progress={null} refresh={vi.fn()} onDownloadStart={vi.fn()} />);
  const download = await screen.findByRole("button", { name: "下載備用模型" }) as HTMLButtonElement;
  expect(download.disabled).toBe(false);
  expect(screen.getByText("雲端服務失敗時才會使用。")).toBeTruthy();
  expect(screen.getByRole("heading", { name: "Small · 465 MB · 建議這台 Mac 使用" })).toBeTruthy();
  expect(screen.queryByText(/下載並使用/)).toBeNull();
  expect(screen.queryByText(/請先儲存/)).toBeNull();
  fireEvent.click(download);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("download_model", { id: "small", activate: true }));
});
it.each([
  ["local", "使用此模型", "模型已下載，使用後即可繼續。", "模型已就緒，可以繼續。"],
  ["gemini", "設為備用", "模型已下載，設為備用後生效。", "備用模型已就緒。"],
])("describes a downloaded model honestly when %s is first", async (provider, button, downloaded, ready) => {
  invoke.mockImplementation(async (command) => command === "list_models" ? [{ ...model, downloaded: true }] : null);
  const view = render(<LocalModelSetup status={{ ...status, stt_provider: provider } as Status} progress={null} refresh={vi.fn()} onDownloadStart={vi.fn()} />);
  expect(await screen.findByText(downloaded)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: button }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_model", { id: "small" }));
  expect(screen.queryByText("雲端服務失敗時才會使用。") === null).toBe(provider === "local");
  invoke.mockImplementation(async (command) => command === "list_models" ? [{ ...model, downloaded: true, active: true }] : null);
  view.rerender(<LocalModelSetup status={{ ...status, stt_provider: provider, model_present: true, model_id: "small" } as Status} progress={null} refresh={vi.fn()} onDownloadStart={vi.fn()} />);
  expect(await screen.findByText(ready)).toBeTruthy();
});

it("says whether the shown model is the current one or the one suggested for this Mac", async () => {
  // 使用者設定的模型還沒下載時，卡片顯示依硬體推薦的模型；要標明是「建議」，免得跟服務列寫的目前模型看起來矛盾。
  const current = { ...model, id: "turbo", label: "Large v3 Turbo", recommended: false, active: true, downloaded: false };
  const suggested = { ...model, id: "q5", label: "Large v3（量化）" };
  invoke.mockImplementation(async (command) => command === "list_models" ? [current, suggested] : null);
  render(<LocalModelSetup status={status} progress={null} refresh={vi.fn()} onDownloadStart={vi.fn()} />);
  expect((await screen.findByRole("heading", { level: 3 })).textContent).toContain("Large v3（量化）");
  expect(screen.getByRole("heading", { level: 3 }).textContent).toContain("建議這台 Mac 使用");
  cleanup();
  invoke.mockImplementation(async (command) => command === "list_models" ? [{ ...current, downloaded: true }, suggested] : null);
  render(<LocalModelSetup status={{ ...status, model_present: true }} progress={null} refresh={vi.fn()} onDownloadStart={vi.fn()} />);
  expect((await screen.findByRole("heading", { level: 3 })).textContent).toContain("目前使用");
});
