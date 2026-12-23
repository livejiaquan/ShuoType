import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { hotkeyConflict } from "../hotkeySettings";
import type { Status } from "../types";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import HotkeySettings from "./HotkeySettings";
afterEach(() => { cleanup(); invoke.mockReset(); });
const status = { hotkey: "F5" } as Status;
const mount = () => render(<HotkeySettings status={status} refresh={vi.fn()} onToast={vi.fn()} />);
it("detects reordered modifiers, aliases, reserved Escape and Fn conflicts", () => {
  expect(hotkeyConflict({ hotkey: "Control+Command+V", paste_last_hotkey: "cmd+ctrl+v", revert_raw_hotkey: "" })).toBe(true);
  expect(hotkeyConflict({ hotkey: "F5", paste_last_hotkey: "Esc", revert_raw_hotkey: "" })).toBe(true);
  expect(hotkeyConflict({ hotkey: "F5", paste_last_hotkey: "", revert_raw_hotkey: "" })).toBe(false);
  expect(hotkeyConflict({ hotkey: "Fn", rewrite_hotkey: "Fn+Space", translate_hotkey: "Fn+Shift" })).toBe(true);
});
it("offers five recorders, target language and native-only presets, detects conflict and disables an action", async () => {
  invoke.mockResolvedValue(null); mount();
  expect(screen.getByRole("button", {name:"改寫選取文字快捷鍵"}).textContent).toContain("Space");
  fireEvent.click(screen.getByRole("button", {name:"聽寫快捷鍵預設"}));
  expect(screen.getByRole("menuitem", {name:"右 Option"})).toBeTruthy();
  fireEvent.keyDown(screen.getByRole("menu"), {key:"Escape"});
  fireEvent.change(screen.getByRole("combobox", {name:"翻譯目標語言"}), {target:{value:"ja"}});
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_target_language", {language:"ja"}));
  cleanup(); render(<HotkeySettings status={{...status, translate_hotkey:"Ctrl+Opt+V"}} refresh={vi.fn()} onToast={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", {name:"貼上上一筆快捷鍵預設"}));
  fireEvent.click(screen.getByRole("menuitem", {name:"Control + Option + V"}));
  expect(screen.getByRole("alert").textContent).toContain("快捷鍵衝突");
  expect(invoke).not.toHaveBeenCalledWith("set_action_hotkey", expect.anything());
  fireEvent.click(screen.getByRole("button", {name:"貼上上一筆快捷鍵預設"}));
  fireEvent.click(screen.getByRole("menuitem", {name:"關閉"}));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_action_hotkey", {action:"paste_last_hotkey",combo:""}));
});
it("records by release and Enter, preserving physical key under Option", async () => {
  invoke.mockResolvedValue(null); mount();
  const button = screen.getByRole("button", {name:"聽寫快捷鍵"});
  fireEvent.click(button);
  fireEvent.keyDown(button, {key:"ç",code:"KeyC",altKey:true,shiftKey:true});
  fireEvent.keyUp(button, {key:"ç",code:"KeyC",altKey:true,shiftKey:true});
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_action_hotkey", {action:"hotkey",combo:"Opt+Shift+C"}));
  await waitFor(() => expect((button as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(button); fireEvent.keyDown(button, {key:"F6",code:"F6"}); fireEvent.keyDown(button, {key:"Enter"});
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_action_hotkey", {action:"hotkey",combo:"F6"}));
});
it("Escape cancels recording without saving or bubbling into the modal", () => {
  const outer = vi.fn();
  render(<div onKeyDown={outer}><HotkeySettings status={status} refresh={vi.fn()} onToast={vi.fn()} /></div>);
  const button = screen.getByRole("button", {name:"聽寫快捷鍵"});
  expect(button.getAttribute("data-tooltip")).toBe("更改快捷鍵");
  fireEvent.click(button);
  expect(button.textContent).toBe("按下新的按鍵 · Esc 取消");
  // 錄製中不再提示「更改快捷鍵」（已在錄製，提示多餘）。
  expect(button.getAttribute("data-tooltip")).toBeNull();
  fireEvent.keyDown(button, {key:"F6",code:"F6"}); fireEvent.keyDown(button, {key:"Escape"}); fireEvent.keyUp(button, {key:"Escape"});
  expect(invoke).not.toHaveBeenCalled(); expect(outer).not.toHaveBeenCalled(); expect(button.textContent).toContain("F5");
});
it("keeps registration failures visible and does not claim success", async () => {
  invoke.mockRejectedValue(new Error("快捷鍵無法註冊")); const toast = vi.fn();
  render(<HotkeySettings status={status} refresh={vi.fn()} onToast={toast} />);
  fireEvent.click(screen.getByRole("button", {name:"換回原文快捷鍵預設"}));
  fireEvent.click(screen.getByRole("menuitem", {name:"Control + Option + Z"}));
  expect((await screen.findByRole("alert")).textContent).toContain("快捷鍵無法註冊"); expect(toast).not.toHaveBeenCalled();
});
it("shows the disabled reason in its action row", () => {
  render(<HotkeySettings status={{...status,hotkey_disabled_actions:[{action:"translate_hotkey",message:"翻譯：與其他快捷鍵衝突，請在設定中更換"}]}} refresh={vi.fn()} onToast={vi.fn()} />);
  expect(screen.getByText("翻譯：與其他快捷鍵衝突，請在設定中更換").parentElement?.querySelector("button")?.getAttribute("aria-label")).toBe("翻譯快捷鍵");
});

it("lists translation languages in the same order from the shared table", () => {
  render(<HotkeySettings status={status} refresh={vi.fn()} onToast={vi.fn()} />);
  const options = [...(screen.getByLabelText("翻譯目標語言") as HTMLSelectElement).options].map((option) => [option.value, option.textContent]);
  expect(options).toEqual([["en","英文"],["ja","日文"],["ko","韓文"],["zh-CN","簡體中文"],["zh-TW","繁體中文"],["es","西班牙文"],["fr","法文"],["de","德文"]]);
});

it("shows the 🌐 key reminder when dictation uses fn, and opens Keyboard settings", async () => {
  invoke.mockResolvedValue(null);
  const { rerender } = render(<HotkeySettings status={status} refresh={vi.fn()} onToast={vi.fn()} />);
  expect(screen.queryByRole("note", {name:"fn 鍵提醒"})).toBeNull();
  rerender(<HotkeySettings status={{...status,hotkey:"Fn"}} refresh={vi.fn()} onToast={vi.fn()} />);
  const note = screen.getByRole("note", {name:"fn 鍵提醒"});
  expect(note.textContent).toContain("「按下 🌐 鍵時」改成「不執行任何動作」");
  fireEvent.click(screen.getByRole("button", {name:"打開鍵盤設定"}));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("open_keyboard_settings"));
});
it("shows the 🌐 reminder right after picking fn from the presets", async () => {
  invoke.mockResolvedValue(null); mount();
  fireEvent.click(screen.getByRole("button", {name:"聽寫快捷鍵預設"}));
  fireEvent.click(screen.getByRole("menuitem", {name:"Fn"}));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_action_hotkey", {action:"hotkey",combo:"Fn"}));
  expect(await screen.findByRole("note", {name:"fn 鍵提醒"})).toBeTruthy();
});

it("lists actions in the home order, keeps the target language next to translate and shows symbol keycaps", () => {
  const { container } = render(<HotkeySettings status={{...status, translate_hotkey:"Ctrl+Opt+T"}} refresh={vi.fn()} onToast={vi.fn()} />);
  const labels = [...container.querySelectorAll(".row-label")].map((node) => node.textContent);
  expect(labels).toEqual(["聽寫", "翻譯", "翻譯目標語言", "改寫選取文字", "貼上上一筆", "換回原文"]);
  expect(screen.queryByRole("heading", {name:"語言"})).toBeNull();
  expect(screen.getByRole("button", {name:"翻譯快捷鍵"}).textContent).toBe("⌃⌥T");
});
it("gives each action its own presets and marks the current one", () => {
  render(<HotkeySettings status={{...status, hotkey:"Fn", translate_hotkey:"Ctrl+Opt+T"}} refresh={vi.fn()} onToast={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", {name:"聽寫快捷鍵預設"}));
  expect(screen.getByRole("menuitem", {name:"Fn"}).getAttribute("aria-current")).toBe("true");
  expect(screen.getByRole("menuitem", {name:"F5"}).getAttribute("aria-current")).toBeNull();
  fireEvent.keyDown(screen.getByRole("menu"), {key:"Escape"});
  fireEvent.click(screen.getByRole("button", {name:"翻譯快捷鍵預設"}));
  const items = screen.getAllByRole("menuitem").map((item) => item.getAttribute("aria-label"));
  expect(items).toEqual(["Control + Option + T", "Control + Shift + T", "關閉"]);
  expect(screen.getByRole("menuitem", {name:"Control + Option + T"}).getAttribute("aria-current")).toBe("true");
});
