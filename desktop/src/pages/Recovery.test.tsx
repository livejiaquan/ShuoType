import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
import Recovery from "./Recovery";
afterEach(cleanup);
beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (command) => {
    if (command === "get_pending_result") return { text: "明天下午三點開會。", raw: "", reason: "paste_failed" };
    if (command === "get_status") return { dictation_state: "idle" };
    return null;
  });
});
it("copies a retained result without pasting or discarding it", async () => {
  render(<Recovery />);
  fireEvent.click(await screen.findByRole("button", { name: "複製結果" }));
  await screen.findByText("已複製。回到輸入框，按 ⌘V 貼上。");
  expect(invoke).toHaveBeenCalledWith("copy_text", { text: "明天下午三點開會。" });
  fireEvent.click(screen.getByRole("button", { name: "稍後處理" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("dismiss_recovery"));
  expect(invoke.mock.calls.some(([command]) => command === "clear_pending_result")).toBe(false);
});
it("keeps selectable text available if clipboard access fails", async () => {
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => {
    if (command === "copy_text") throw new Error("clipboard unavailable");
    return original(command, args);
  });
  render(<Recovery />);
  fireEvent.click(await screen.findByRole("button", { name: "複製結果" }));
  await screen.findByRole("alert");
  expect(screen.getByText("明天下午三點開會。")).toBeTruthy();
});

it("shows the current empty response separately from an older retained result", async () => {
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => command === "get_recovery_notice"
    ? { session: 2, outcome: "empty_transcript", recovery_available: false }
    : original(command, args));
  render(<Recovery />);
  await screen.findByRole("heading", { name: "有收到錄音，但辨識沒有回傳文字" });
  expect(screen.getByRole("heading", { name: "先前保留的文字" })).toBeTruthy();
  expect(screen.getByText("明天下午三點開會。")).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "文字還在，不用重講。" })).toBeNull();
});

it("explains a failed translation and copies its source without implying a paste occurred", async () => {
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => {
    if (command === "get_recovery_notice") return {session:1, phase:"finished", outcome:"translate_failed", recovery_available:true};
    if (command === "get_pending_result") return {recovery_id:99, text:"中文原文", raw:"中文原文", reason:"translate_failed"};
    return original(command, args);
  });
  render(<Recovery />);
  await screen.findByRole("heading", {name:"翻譯失敗，原文已保留"});
  expect(screen.getByText(/沒有貼上任何文字/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:"複製結果"}));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("copy_text", {text:"中文原文"}));
});
