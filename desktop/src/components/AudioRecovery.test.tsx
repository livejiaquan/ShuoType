import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import AudioRecovery from "./AudioRecovery";
afterEach(cleanup);
beforeEach(() => {
  invoke.mockReset();
});
it("never sends retained audio without a separate retry confirmation", async () => {
  let clip: { id: number; seconds_left: number; running: boolean } | null = { id: 9, seconds_left: 110, running: false };
  invoke.mockImplementation(async (command) => { if (command === "get_stt_services") return { active: "elevenlabs", services: [] }; if (command === "get_audio_recovery") return clip; if (command === "retry_audio_recovery") clip = null; return null; });
  const recovered = vi.fn();
  render(<AudioRecovery idle onRecovered={recovered} />);
  await screen.findByText("上一段音訊還可以重試");
  expect(invoke).not.toHaveBeenCalledWith("retry_audio_recovery", expect.anything());
  fireEvent.click(screen.getByRole("button", { name: "重新辨識…" }));
  expect(await screen.findByText(/可能再次計費/)).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith("retry_audio_recovery", expect.anything());
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識" }));
  await waitFor(() => expect(recovered).toHaveBeenCalledOnce());
  expect(invoke).toHaveBeenCalledWith("retry_audio_recovery", { id: 9, expectedProvider: "elevenlabs" });
  expect(invoke).not.toHaveBeenCalledWith("copy_text", expect.anything());
  expect(screen.getByRole("status").textContent).toContain("請按「複製結果」");
});
it("keeps a failed retry actionable and allows discarding the retained recording", async () => {
  let clip: { id: number; seconds_left: number; running: boolean } | null = { id: 2, seconds_left: 100, running: false };
  invoke.mockImplementation(async (command) => {
    if (command === "get_stt_services") return { active: "elevenlabs", services: [] }; if (command === "get_audio_recovery") return clip;
    if (command === "retry_audio_recovery") throw new Error("網路中斷");
    if (command === "discard_audio_recovery") clip = null;
  });
  const recovered = vi.fn();
  render(<AudioRecovery idle onRecovered={recovered} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識…" }));
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識" }));
  expect((await screen.findByRole("alert")).textContent).toBe("網路中斷");
  expect(recovered).not.toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "重新辨識…" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "清除音訊" }));
  await screen.findByText("暫存音訊已清除。");
  expect(screen.queryByRole("button", { name: "重新辨識…" })).toBeNull();
});
it("cancels an in-flight retry without showing cancellation as a new failure", async () => {
  let clip: { id: number; seconds_left: number; running: boolean } | null = { id: 3, seconds_left: 90, running: false };
  let rejectRetry!: (reason: Error) => void;
  invoke.mockImplementation((command) => {
    if (command === "get_stt_services") return Promise.resolve({ active: "elevenlabs", services: [] });
    if (command === "get_audio_recovery") return Promise.resolve(clip);
    if (command === "retry_audio_recovery") return new Promise((_resolve, reject) => { rejectRetry = reject; });
    if (command === "discard_audio_recovery") { clip = null; rejectRetry(new Error("已取消")); }
    return Promise.resolve();
  });
  const recovered = vi.fn();
  render(<AudioRecovery idle onRecovered={recovered} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識…" }));
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("retry_audio_recovery", { id: 3, expectedProvider: "elevenlabs" }));
  fireEvent.click(await screen.findByRole("button", { name: "取消並清除音訊" }));
  await screen.findByText("暫存音訊已清除。");
  expect(screen.queryByRole("alert")).toBeNull();
  expect(recovered).not.toHaveBeenCalled();
});

it("confirms the effective Gemini destination and rejects a changed route", async () => {
  let active = "gemini";
  invoke.mockImplementation(async (cmd) => {
    if (cmd === "get_audio_recovery") return { id: 7, seconds_left: 100, running: false };
    if (cmd === "get_stt_services") return { active, services: [] };
  });
  render(<AudioRecovery idle onRecovered={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識…" }));
  const consent = await screen.findByText(/generativelanguage.googleapis.com/);
  expect(consent.textContent).toContain("Google Gemini");
  expect(consent.textContent).toContain("可能再次計費");
  active = "elevenlabs";
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識" }));
  const alert = await screen.findByRole("alert");
  expect(alert.textContent).toContain("辨識服務已變更");
  expect(alert.textContent).not.toContain("Error:");
  expect(invoke).not.toHaveBeenCalledWith("retry_audio_recovery", expect.anything());
});

it("does not send audio discarded while rechecking the confirmed route", async () => {
  let clip: { id: number; seconds_left: number; running: boolean } | null = { id: 12, seconds_left: 80, running: false };
  let reads = 0;
  let finish!: (value: { active: string }) => void;
  invoke.mockImplementation((cmd) => {
    if (cmd === "get_audio_recovery") return Promise.resolve(clip);
    if (cmd === "get_stt_services") return ++reads === 1 ? Promise.resolve({ active: "gemini" }) : new Promise((resolve) => { finish = resolve; });
    if (cmd === "discard_audio_recovery") clip = null;
    return Promise.resolve();
  });
  render(<AudioRecovery idle onRecovered={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識…" }));
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識" }));
  fireEvent.click(await screen.findByRole("button", { name: "取消並清除音訊" }));
  await screen.findByText("暫存音訊已清除。");
  finish({ active: "gemini" });
  await waitFor(() => expect(screen.queryByText("正在重新辨識")).toBeNull());
  expect(invoke).not.toHaveBeenCalledWith("retry_audio_recovery", expect.anything());
});

it("shows a route-check failure without the Error: prefix", async () => {
  invoke.mockImplementation(async (cmd) => {
    if (cmd === "get_audio_recovery") return { id: 5, seconds_left: 100, running: false };
    if (cmd === "get_stt_services") return { active: "local", services: [] };
  });
  render(<AudioRecovery idle onRecovered={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識…" }));
  expect((await screen.findByRole("alert")).textContent).toBe("無法確認可用的雲端辨識服務，請稍後再試。");
});
