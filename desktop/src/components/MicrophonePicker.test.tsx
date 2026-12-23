import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import MicrophoneRow from "./MicrophoneRow";
import MicrophonePicker from "./MicrophonePicker";
import { microphoneSummary } from "../microphones";
import type { MicLevel, MicrophonesView, Status } from "../types";

afterEach(() => { cleanup(); vi.restoreAllMocks(); });
beforeEach(() => {
  invoke.mockReset();
  invoke.mockResolvedValue(null);
  vi.spyOn(HTMLDialogElement.prototype, "showModal").mockImplementation(function (this: HTMLDialogElement) { this.open = true; });
});

const mics = (over: Partial<MicrophonesView> = {}): MicrophonesView => ({
  ranking: ["DJI Mic 2", "auto", "AirPods Pro"],
  devices: [
    { name: "MacBook Air 麥克風", kind: "built_in", ambiguous: false },
    { name: "AirPods Pro", kind: "bluetooth", ambiguous: false },
    { name: "Rode NT-USB", kind: "usb", ambiguous: false },
    { name: "Microsoft Teams Audio", kind: "virtual", ambiguous: false },
  ],
  current_item: "auto",
  current_device: "Rode NT-USB",
  ...over,
});
const statusWith = (microphones: MicrophonesView, over: Partial<Status> = {}) =>
  ({ microphones, input_devices: [], dictation_state: "idle", microphone_permission: "authorized", ...over }) as unknown as Status;
const idleMic = { active: false, level: 0, generation: 0, passed: false, timed_out: false } satisfies MicLevel;

function openPicker(microphones = mics(), over: Partial<Status> = {}, mic: MicLevel = idleMic) {
  const onChanged = vi.fn(), onClose = vi.fn();
  const view = render(<MicrophonePicker status={statusWith(microphones, over)} mic={mic} onChanged={onChanged} onClose={onClose} />);
  return { onChanged, onClose, view };
}
/** 後端狀態更新（每 2 秒輪詢、聽寫狀態事件）後重畫。 */
function refreshPicker({ view, onChanged, onClose }: ReturnType<typeof openPicker>, microphones = mics(), over: Partial<Status> = {}) {
  view.rerender(<MicrophonePicker status={statusWith(microphones, over)} mic={idleMic} onChanged={onChanged} onClose={onClose} />);
}
const settle = () => new Promise((resolve) => setTimeout(resolve, 20));
const commands = () => invoke.mock.calls.map(([command]) => command);
const starts = () => invoke.mock.calls.filter(([command]) => command === "mic_test_start").map(([, args]) => args);

it("summarises the first choice in three states and only warns when it is missing", () => {
  expect(microphoneSummary(mics({ ranking: ["auto", "DJI Mic 2"] }))).toEqual({ text: "自動（目前：Rode NT-USB）", warn: false });
  expect(microphoneSummary(mics({ ranking: ["Rode NT-USB", "auto"], current_item: "Rode NT-USB" }))).toEqual({ text: "Rode NT-USB", warn: false });
  expect(microphoneSummary(mics())).toEqual({ text: "DJI Mic 2 未連接，改用 Rode NT-USB", warn: true });
  expect(microphoneSummary(mics({ current_item: null, current_device: null }))).toEqual({ text: "DJI Mic 2 未連接，改用 系統預設", warn: true });
});

it("shows one row with the summary and opens the picker from 更改…", async () => {
  render(<MicrophoneRow status={statusWith(mics())} mic={idleMic} onChanged={vi.fn()} />);
  const summary = screen.getByText("DJI Mic 2 未連接，改用 Rode NT-USB");
  expect(summary.className).toContain("warn");
  expect(screen.queryByText("麥克風測試")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "更改…" }));
  expect(screen.getByRole("heading", { name: "選擇麥克風" })).toBeTruthy();
  await waitFor(() => expect(commands()).toContain("mic_test_start"));
});

it("opens the picker directly when the capsule asks for the microphone", () => {
  const onFocusHandled = vi.fn();
  render(<MicrophoneRow status={statusWith(mics())} mic={idleMic} onChanged={vi.fn()} focusRequested onFocusHandled={onFocusHandled} />);
  expect(screen.getByRole("heading", { name: "選擇麥克風" })).toBeTruthy();
  expect(onFocusHandled).toHaveBeenCalled();
});

it("lists auto and connected physical devices, with virtual ones folded away", () => {
  openPicker();
  const group = screen.getByRole("radiogroup", { name: "麥克風" });
  const radios = within(group).getAllByRole("radio");
  expect(radios.map((r) => (r.closest("label")?.querySelector(".mic-option-name")?.textContent))).toEqual(["自動（建議）", "DJI Mic 2", "AirPods Pro", "MacBook Air 麥克風", "Rode NT-USB"]);
  // 目前實際用的是「自動」，寫出自動選到哪一支；排第一的 DJI 沒接上，灰字列出、不能選。
  expect((radios[0] as HTMLInputElement).checked).toBe(true);
  expect(radios[0]!.closest("label")?.textContent).toContain("目前：Rode NT-USB");
  expect((radios[1] as HTMLInputElement).disabled).toBe(true);
  expect(radios[1]!.closest("label")?.textContent).toContain("未連接");
  expect(group.textContent).not.toContain("藍牙");
  const toggle = screen.getByRole("button", { name: /其他裝置（1）/ });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByText("Microsoft Teams Audio")).toBeNull();
  fireEvent.click(toggle);
  expect(screen.getByText("Microsoft Teams Audio")).toBeTruthy();
});

it("hides the other devices section when there are none", () => {
  openPicker(mics({ devices: mics().devices.filter((d) => d.kind !== "virtual") }));
  expect(screen.queryByRole("button", { name: /其他裝置/ })).toBeNull();
});

it("keeps the level meter running while the picker is open, like the macOS Sound input meter", async () => {
  openPicker();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  expect(starts()).toEqual([{ continuous: true }]);
});

it("applies a choice immediately and restarts the level test on the new device", async () => {
  const { onChanged } = openPicker();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  fireEvent.click(screen.getByRole("radio", { name: "MacBook Air 麥克風" }));
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "set_input_device", "mic_test_start"]));
  expect(starts()).toEqual([{ continuous: true }, { continuous: true }]);
  expect(invoke).toHaveBeenCalledWith("set_input_device", { name: "MacBook Air 麥克風" });
  expect(onChanged).toHaveBeenCalled();
  expect((screen.getByRole("radio", { name: "MacBook Air 麥克風" }) as HTMLInputElement).checked).toBe(true);
});

it("moves auto to the top even when it is already the fallback in use", async () => {
  openPicker();
  fireEvent.click(screen.getByRole("radio", { name: "自動（建議）" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_input_device", { name: "" }));
});

it("keeps the old choice and shows the error when saving fails", async () => {
  invoke.mockImplementation(async (command: string) => { if (command === "set_input_device") throw "設定無法儲存"; return null; });
  openPicker();
  fireEvent.click(screen.getByRole("radio", { name: "AirPods Pro" }));
  expect((await screen.findByRole("alert")).textContent).toBe("設定無法儲存");
  expect((screen.getByRole("radio", { name: "自動（建議）" }) as HTMLInputElement).checked).toBe(true);
});

it("does not restart the level test when the choice is saved after the dialog closed", async () => {
  let release: (value: null) => void = () => {};
  invoke.mockImplementation((command: string) => command === "set_input_device" ? new Promise((resolve) => { release = resolve; }) : Promise.resolve(null));
  const { view } = openPicker();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  fireEvent.click(screen.getByRole("radio", { name: "MacBook Air 麥克風" }));
  view.unmount();
  release(null);
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "set_input_device", "mic_test_stop"]));
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(commands()).toEqual(["mic_test_start", "set_input_device", "mic_test_stop"]);
});

it("does not open the microphone while dictating and stops the test on close", async () => {
  openPicker(mics(), { dictation_state: "recording" });
  await Promise.resolve();
  expect(commands()).not.toContain("mic_test_start");
  cleanup();
  invoke.mockClear();
  const { view } = openPicker();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  view.unmount();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "mic_test_stop"]));
});

it("resumes the meter when the window comes back into focus, and not after closing", async () => {
  // 視窗失焦時後端會先放掉麥克風；回到視窗再接著量。
  const { view } = openPicker();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  window.dispatchEvent(new Event("focus"));
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "mic_test_start"]));
  expect(starts()).toEqual([{ continuous: true }, { continuous: true }]);
  view.unmount();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "mic_test_start", "mic_test_stop"]));
  window.dispatchEvent(new Event("focus"));
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(commands()).toEqual(["mic_test_start", "mic_test_start", "mic_test_stop"]);
});

it("does not resume the meter on focus while editing the order", async () => {
  openPicker();
  fireEvent.click(screen.getByRole("button", { name: "編輯順序…" }));
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "mic_test_stop"]));
  window.dispatchEvent(new Event("focus"));
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(commands()).toEqual(["mic_test_start", "mic_test_stop"]);
});

it("offers to test again after the meter stopped at its time limit", async () => {
  openPicker(mics(), {}, { ...idleMic, passed: true, timed_out: true });
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  expect(screen.getByText(/測試已停止/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "再測一次" }));
  await waitFor(() => expect(starts()).toEqual([{ continuous: true }, { continuous: true }]));
});

it("does not reopen the microphone in the background after dictating in another app", async () => {
  const picker = openPicker();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  // 切到 TextEdit：後端 Focused(false) 已放掉麥克風；在那裡聽寫，狀態 processing → idle。
  const focused = vi.spyOn(document, "hasFocus").mockReturnValue(false);
  refreshPicker(picker, mics(), { dictation_state: "processing" });
  refreshPicker(picker, mics(), { dictation_state: "idle" });
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "mic_test_stop"]));
  await settle();
  expect(commands()).toEqual(["mic_test_start", "mic_test_stop"]);
  // 回到視窗才接著量。
  focused.mockReturnValue(true);
  window.dispatchEvent(new Event("focus"));
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "mic_test_stop", "mic_test_start"]));
});

it("waits for the window to come to the front before opening the microphone", async () => {
  // 膠囊「換麥克風」打開視窗時，對話框可能比視窗拿到焦點更早出現。
  const focused = vi.spyOn(document, "hasFocus").mockReturnValue(false);
  openPicker();
  await settle();
  expect(commands()).toEqual([]);
  focused.mockReturnValue(true);
  window.dispatchEvent(new Event("focus"));
  await waitFor(() => expect(starts()).toEqual([{ continuous: true }]));
});

it("switches the meter to the new microphone when the choice changes outside the picker", async () => {
  // 開著視窗插上 USB 麥克風讓「自動」改選它，或從選單列換：後端測試還在量舊的那支。
  const picker = openPicker();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  refreshPicker(picker, mics({ current_device: "MacBook Air 麥克風" }));
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "mic_test_stop", "mic_test_start"]));
  // 同一支的狀態更新不重開。
  refreshPicker(picker, mics({ current_device: "MacBook Air 麥克風" }));
  await settle();
  expect(commands()).toEqual(["mic_test_start", "mic_test_stop", "mic_test_start"]);
});

it("restarts the meter only once when a choice in the picker changes the microphone", async () => {
  const picker = openPicker();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  fireEvent.click(screen.getByRole("radio", { name: "MacBook Air 麥克風" }));
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "set_input_device", "mic_test_start"]));
  const picked = { ranking: ["MacBook Air 麥克風", "DJI Mic 2", "auto", "AirPods Pro"], current_item: "MacBook Air 麥克風" };
  refreshPicker(picker, mics({ ...picked, current_device: "MacBook Air 麥克風" }));
  await settle();
  expect(commands()).toEqual(["mic_test_start", "set_input_device", "mic_test_start"]);
  // 之後再換支（例如拔掉它改用別支），照樣跟上。
  refreshPicker(picker, mics({ ...picked, current_device: "Rode NT-USB" }));
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "set_input_device", "mic_test_start", "mic_test_stop", "mic_test_start"]));
});

it("leaves the microphone alone when it changes while the window is in the background", async () => {
  const picker = openPicker();
  await waitFor(() => expect(commands()).toEqual(["mic_test_start"]));
  const focused = vi.spyOn(document, "hasFocus").mockReturnValue(false);
  refreshPicker(picker, mics({ current_device: "MacBook Air 麥克風" }));
  refreshPicker(picker, mics({ current_device: "MacBook Air 麥克風" }));
  await settle();
  expect(commands()).toEqual(["mic_test_start"]);
  focused.mockReturnValue(true);
  window.dispatchEvent(new Event("focus"));
  await waitFor(() => expect(commands()).toEqual(["mic_test_start", "mic_test_start"]));
  refreshPicker(picker, mics({ current_device: "MacBook Air 麥克風" }));
  await settle();
  expect(commands()).toEqual(["mic_test_start", "mic_test_start"]);
});

it("closes with Escape and the Done button", () => {
  const { onClose } = openPicker();
  fireEvent(screen.getByRole("dialog"), new Event("cancel", { cancelable: true }));
  expect(onClose).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  expect(onClose).toHaveBeenCalledTimes(2);
});

it("edits the order inside the same dialog, including auto and missing devices", async () => {
  const { onChanged } = openPicker();
  fireEvent.click(screen.getByRole("button", { name: "編輯順序…" }));
  expect(screen.getByRole("heading", { name: "編輯順序" })).toBeTruthy();
  await waitFor(() => expect(commands()).toContain("mic_test_stop"));
  const list = screen.getByRole("list", { name: "麥克風順序" });
  const rows = within(list).getAllByRole("listitem");
  expect(rows.map((r) => r.querySelector(".mic-order-name")?.textContent)).toEqual(["DJI Mic 2", "自動", "AirPods Pro"]);
  expect(rows[0]?.textContent).toContain("未連接");
  expect(rows[1]?.textContent).not.toContain("未連接");
  expect(within(rows[1]!).queryByRole("button")).toBeNull();
  expect(within(rows[2]!).queryByRole("button")).toBeNull();
  // 沒有序號、沒有上下箭頭。
  expect(list.querySelector(".mic-rank-index, [aria-label^=\"上移\"]")).toBeNull();
  expect(list.textContent).not.toMatch(/[↑↓]/);

  invoke.mockClear();
  fireEvent.keyDown(rows[2]!, { key: "ArrowUp" });
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.keyDown(rows[2]!, { key: "ArrowUp", altKey: true });
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_microphone_ranking", { ranking: ["DJI Mic 2", "AirPods Pro", "auto"] }));
  expect(onChanged).toHaveBeenCalled();

  invoke.mockClear();
  fireEvent.click(screen.getByRole("button", { name: "移除 DJI Mic 2" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_microphone_ranking", { ranking: ["AirPods Pro", "auto"] }));

  invoke.mockClear();
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  expect(screen.getByRole("heading", { name: "選擇麥克風" })).toBeTruthy();
  await waitFor(() => expect(commands()).toContain("mic_test_start"));
});

it("drags a row in edit mode and saves only when dropped somewhere new", async () => {
  openPicker();
  fireEvent.click(screen.getByRole("button", { name: "編輯順序…" }));
  invoke.mockClear();
  const list = screen.getByRole("list", { name: "麥克風順序" });
  const first = within(list).getAllByRole("listitem")[0]!;
  fireEvent.pointerDown(first, { button: 0, pointerId: 1, clientY: 0 });
  fireEvent.pointerUp(list);
  expect(commands()).not.toContain("set_microphone_ranking");
  fireEvent.pointerDown(first, { button: 0, pointerId: 1, clientY: 0 });
  // happy-dom 的列高度都是 0：游標在所有列下方＝拖到最後。
  fireEvent.pointerMove(list, { clientY: 500 });
  fireEvent.pointerUp(list);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_microphone_ranking", { ranking: ["auto", "AirPods Pro", "DJI Mic 2"] }));
});

it("names the device auto is using only while auto is the choice in use", () => {
  openPicker(mics({ ranking: ["Rode NT-USB", "auto"], current_item: "Rode NT-USB" }));
  const auto = screen.getByRole("radio", { name: "自動（建議）" });
  expect(auto.closest("label")?.textContent).toBe("自動（建議）");
  // 排第一的裝置有接上：不多列「未連接」。
  expect(screen.queryByText("未連接")).toBeNull();
  cleanup();
  openPicker(mics({ ranking: ["auto"], current_item: "auto", current_device: null }));
  expect(screen.getByRole("radio", { name: "自動（建議）" }).closest("label")?.textContent).toContain("目前：系統預設");
});

it("offers 編輯順序… only after two or more devices have been chosen", () => {
  openPicker(mics({ ranking: ["auto"] }));
  expect(screen.queryByRole("button", { name: "編輯順序…" })).toBeNull();
  cleanup();
  openPicker(mics({ ranking: ["Rode NT-USB", "auto"], current_item: "Rode NT-USB" }));
  expect(screen.queryByRole("button", { name: "編輯順序…" })).toBeNull();
  cleanup();
  openPicker(mics({ ranking: ["Rode NT-USB", "auto", "AirPods Pro"], current_item: "Rode NT-USB" }));
  expect(screen.getByRole("button", { name: "編輯順序…" })).toBeTruthy();
});
