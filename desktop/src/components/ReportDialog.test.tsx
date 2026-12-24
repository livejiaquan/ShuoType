import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import ReportDialog from "./ReportDialog";
import HelpMenu from "./HelpMenu";
import type { Status } from "../types";
afterEach(() => { cleanup(); invoke.mockReset(); });

it("shows exactly what will be copied and copies description, environment and log only", async () => {
  invoke.mockImplementation(async (command) => command === "get_report_info"
    ? { os_version: "26.6.2", architecture: "aarch64", memory_gb: 16, log_tail: "t1  INFO started（×3）" } : null);
  const close = vi.fn();
  render(<ReportDialog status={{ stt_label: "ElevenLabs", effective_mode: "clean", llm_provider: "custom" } as Status} onClose={close} />);
  expect(screen.getByRole("button", { name: "複製回報內容" }).className).toBe("btn-primary");
  const copy = screen.getByRole("button", { name: "複製回報內容" });
  await waitFor(() => expect((copy as HTMLButtonElement).disabled).toBe(false));
  fireEvent.change(screen.getByRole("textbox", { name: /發生了什麼事/ }), { target: { value: "Slack 裡沒有貼上" } });
  const preview = screen.getByLabelText("回報內容預覽").textContent ?? "";
  expect(preview).toContain("Slack 裡沒有貼上");
  expect(preview).toContain("macOS 26.6.2 · aarch64 · 16 GB");
  expect(preview).toContain("語音辨識：ElevenLabs");
  expect(preview).toContain("AI 整理：已開啟（自訂服務）\n");
  expect(preview).toContain("t1  INFO started（×3）");
  fireEvent.click(copy);
  // 複製後說明要貼到哪裡，並可直接打開 GitHub 的新 issue 頁（網址由後端決定）。
  expect((await screen.findByRole("status")).textContent).toBe("已複製，到 GitHub 新增問題後貼上。");
  expect(invoke).toHaveBeenCalledWith("copy_text", { text: preview });
  expect(screen.getByRole("button", { name: "打開 GitHub 回報頁" }).className).toBe("btn-primary");
  expect(close).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "打開 GitHub 回報頁" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("open_issue_page"));
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  expect(close).toHaveBeenCalled();
});

it.each([
  [{ effective_mode: "intent", llm_provider: "custom", endpoint_origin: "https://generativelanguage.googleapis.com" }, "AI 整理：已開啟（Google Gemini）\n"],
  [{ effective_mode: "intent", llm_provider: "custom", endpoint_origin: "https://api.openai.com" }, "AI 整理：已開啟（OpenAI）\n"],
  [{ effective_mode: "intent", llm_provider: "custom", endpoint_origin: "https://llm.example.com" }, "AI 整理：已開啟（自訂服務）\n"],
  [{ effective_mode: "intent", llm_provider: "custom", endpoint_origin: "不是網址" }, "AI 整理：已開啟（自訂服務）\n"],
  [{ effective_mode: "clean", llm_provider: "apple", endpoint_origin: null }, "AI 整理：已開啟（Apple Intelligence）\n"],
  [{ effective_mode: "raw", llm_provider: "custom", endpoint_origin: "https://generativelanguage.googleapis.com" }, "AI 整理：不整理\n"],
  [{ effective_mode: "raw", llm_provider: "off" }, "AI 整理：不整理\n"],
  [{ effective_mode: "intent", llm_provider: "new-provider" }, "AI 整理：已開啟（new-provider）\n"],
  [{}, "AI 整理：未確認\n"],
])("names the polish setup in words, not internal codes: %o", async (patch, expected) => {
  invoke.mockImplementation(async () => ({ os_version: "26", architecture: "aarch64", memory_gb: 16, log_tail: "" }));
  render(<ReportDialog status={patch as Status} onClose={vi.fn()} />);
  await waitFor(() => expect((screen.getByRole("button", { name: "複製回報內容" }) as HTMLButtonElement).disabled).toBe(false));
  expect(screen.getByLabelText("回報內容預覽").textContent).toContain(expected);
});

const renderReady = async () => {
  invoke.mockImplementation(async (command) => command === "get_report_info" ? { os_version: "26", architecture: "aarch64", memory_gb: 16, log_tail: "" } : null);
  const close = vi.fn();
  render(<ReportDialog status={null} onClose={close} />);
  await waitFor(() => expect((screen.getByRole("button", { name: "複製回報內容" }) as HTMLButtonElement).disabled).toBe(false));
  return close;
};
const cancel = () => fireEvent(screen.getByRole("dialog"), new Event("cancel", { cancelable: true }));

it("closes right away when nothing was typed, by Escape or 取消", async () => {
  const close = await renderReady();
  cancel();
  expect(close).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(close).toHaveBeenCalledTimes(2);
});

it("asks before dropping a typed description, with keep-editing focused", async () => {
  const close = await renderReady();
  fireEvent.change(screen.getByRole("textbox", { name: /發生了什麼事/ }), { target: { value: "沒有貼上" } });
  cancel();
  expect(close).not.toHaveBeenCalled();
  expect(screen.getByText("關閉後，剛剛輸入的內容不會保留。")).toBeTruthy();
  await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("button", { name: "繼續編輯" })));
  // 確認中再按 Esc＝繼續編輯。
  cancel();
  expect(screen.queryByText("關閉後，剛剛輸入的內容不會保留。")).toBeNull();
  expect((screen.getByRole("textbox", { name: /發生了什麼事/ }) as HTMLTextAreaElement).value).toBe("沒有貼上");
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  fireEvent.click(screen.getByRole("button", { name: "關閉" }));
  expect(close).toHaveBeenCalledTimes(1);
});

it("closes on a click outside like the settings window, confirming first when there is a draft", async () => {
  const close = await renderReady();
  const dialog = screen.getByRole("dialog");
  dialog.getBoundingClientRect = () => ({ left: 100, right: 500, top: 100, bottom: 400, width: 400, height: 300, x: 100, y: 100, toJSON: () => ({}) });
  fireEvent.click(dialog, { clientX: 5, clientY: 5 });
  expect(close).toHaveBeenCalledTimes(1);
  fireEvent.change(screen.getByRole("textbox", { name: /發生了什麼事/ }), { target: { value: "x" } });
  fireEvent.click(dialog, { clientX: 5, clientY: 5 });
  expect(close).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("button", { name: "繼續編輯" })).toBeTruthy();
});

it("does not ask once the report was copied, and editing afterwards asks to copy again", async () => {
  const close = await renderReady();
  const box = screen.getByRole("textbox", { name: /發生了什麼事/ });
  fireEvent.change(box, { target: { value: "沒有貼上" } });
  fireEvent.click(screen.getByRole("button", { name: "複製回報內容" }));
  await screen.findByRole("status");
  fireEvent.change(box, { target: { value: "沒有貼上，只在 Slack" } });
  expect(screen.queryByRole("status")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "複製回報內容" }));
  await screen.findByRole("status");
  expect(invoke).toHaveBeenLastCalledWith("copy_text", { text: expect.stringContaining("只在 Slack") });
  cancel();
  expect(close).toHaveBeenCalledTimes(1);
});

it("shows a copy failure inside the dialog", async () => {
  await renderReady();
  invoke.mockImplementation(async (command) => { if (command === "copy_text") throw "denied"; return null; });
  fireEvent.click(screen.getByRole("button", { name: "複製回報內容" }));
  expect((await screen.findByRole("alert")).textContent).toBe("無法複製，請稍後再試。");
});

it("help menu offers shortcuts and report, and Escape returns focus to the trigger", async () => {
  const shortcuts = vi.fn(); const report = vi.fn();
  render(<HelpMenu onShortcuts={shortcuts} onReport={report} />);
  const trigger = screen.getByRole("button", { name: "說明" });
  fireEvent.click(trigger);
  await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("menuitem", { name: "快捷鍵設定" })));
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(screen.queryByRole("menu")).toBeNull();
  expect(document.activeElement).toBe(trigger);
  fireEvent.click(trigger);
  fireEvent.click(screen.getByRole("menuitem", { name: "回報問題…" }));
  expect(report).toHaveBeenCalled(); expect(shortcuts).not.toHaveBeenCalled();
  expect(screen.queryByRole("menu")).toBeNull();
});
