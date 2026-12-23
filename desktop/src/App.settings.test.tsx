import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
const { invoke, handlers } = vi.hoisted(() => ({ invoke: vi.fn(), handlers: new Map<string, (event: {payload: string}) => void>() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async (name, handler) => { handlers.set(name, handler); return () => handlers.delete(name); }) }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({startDragging: vi.fn(async () => {})}) }));
vi.mock("./pages/Home", () => ({ default: ({status, gotoSettings, gotoSetup}: any) => <><h1>首頁</h1><span data-testid="home-hotkey">{status?.hotkey}</span><button onClick={gotoSettings}>隱私設定 →</button><button onClick={gotoSetup}>首次設定</button></> }));
vi.mock("./pages/Onboarding", () => ({ default: ({initialStep}: any) => <><h1>首次設定頁</h1><span data-testid="setup-step">{initialStep ?? "first-unfinished"}</span></> }));
vi.mock("./pages/Settings", () => ({ default: ({initialSection, onOpenSetup, focusTarget, navigationNotice}: any) => <><p>{navigationNotice}</p><span data-testid="settings-focus">{focusTarget}</span><h1 id="settings-modal-title">{initialSection}</h1><button onClick={onOpenSetup}>繼續設定</button></> }));
vi.mock("./components/AudioRecovery", () => ({default: () => null}));
import App from "./App";
import { FakeMutationObserver } from "./fakeMutationObserver";
beforeEach(() => {
  invoke.mockImplementation(async (command) => command === "get_status" ? {input_devices:[],dictation_state:"idle",history_enabled:true,setup_completed:true} : null);
  // happy-dom does not implement top-layer focus containment; real browser QA checks it.
  vi.spyOn(HTMLDialogElement.prototype, "showModal").mockImplementation(function (this: HTMLDialogElement) { this.open = true; });
  vi.spyOn(HTMLDialogElement.prototype, "close").mockImplementation(function (this: HTMLDialogElement) { this.open = false; });
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); invoke.mockReset(); handlers.clear(); FakeMutationObserver.reset(); });
async function ready() { render(<App />); await screen.findByRole("button", {name:"隱私設定 →"}); }
it("opens from the gear, closes with X, restores focus and preserves the underlying page", async () => {
  await ready(); const opener = screen.getByRole("button", {name:"設定"}); opener.focus(); fireEvent.click(opener);
  expect(screen.getByRole("dialog").getAttribute("aria-modal")).toBe("true"); expect(screen.getByRole("heading", {name:"general"})).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:"關閉設定"}));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull()); expect(document.activeElement).toBe(opener); expect(screen.getByRole("heading", {name:"首頁"})).toBeTruthy();
});
it("Escape and backdrop close the modal; clicks inside do not", async () => {
  await ready(); fireEvent.click(screen.getByRole("button", {name:"設定"}));
  fireEvent.click(screen.getByRole("heading", {name:"general"})); expect(screen.getByRole("dialog")).toBeTruthy();
  fireEvent(screen.getByRole("dialog"), new Event("cancel", {cancelable:true}));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.click(screen.getByRole("button", {name:"設定"})); fireEvent.click(screen.getByRole("dialog"), {clientX:-1,clientY:-1});
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});
it("privacy entry opens the requested category while onboarding stays a page", async () => {
  await ready(); fireEvent.click(screen.getByRole("button", {name:"隱私設定 →"})); expect(screen.getByRole("heading", {name:"privacy"})).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:"繼續設定"})); expect(screen.queryByRole("dialog")).toBeNull(); expect(screen.getByRole("heading", {name:"首次設定頁"})).toBeTruthy();
});
it("history's retention summary opens the privacy category", async () => {
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "get_history" ? Promise.resolve([]) : original(command, args));
  await ready(); fireEvent.click(screen.getByRole("button", {name:"歷史紀錄"}));
  fireEvent.click(await screen.findByRole("button", {name:"調整"}));
  expect(screen.getByRole("heading", {name:"privacy"})).toBeTruthy();
});
it("help menu names what it opens: the shortcut settings", async () => {
  await ready(); fireEvent.click(screen.getByRole("button", {name:"說明"}));
  fireEvent.click(screen.getByRole("menuitem", {name:"快捷鍵設定"}));
  expect(screen.getByRole("heading", {name:"general"})).toBeTruthy();
});
it("opening settings puts focus on the page title, not the close button", async () => {
  await ready(); fireEvent.click(screen.getByRole("button", {name:"設定"}));
  // 測試裡的設定頁是替身（標題不可聚焦），焦點退回視窗本身；重點是不落在 ×。
  expect(document.activeElement).not.toBe(screen.getByRole("button", {name:"關閉設定"}));
  expect(screen.getByRole("dialog").contains(document.activeElement)).toBe(true);
});
it("settings opened from the help menu hand focus back to the ? button when closed", async () => {
  await ready(); const help = screen.getByRole("button", {name:"說明"});
  fireEvent.click(help); fireEvent.click(screen.getByRole("menuitem", {name:"快捷鍵設定"}));
  fireEvent.click(screen.getByRole("button", {name:"關閉設定"}));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull()); expect(document.activeElement).toBe(help);
});
it.each([ ["settings","general"], ["speech","ai"], ["polish","ai"], ["privacy","privacy"], ["about","about"] ])("redirects the %s native route into %s", async (route, category) => {
  await ready(); act(() => handlers.get("navigate-page")?.({payload:route})); expect(screen.getByRole("heading", {name:category})).toBeTruthy();
});
it("menu bar's history route closes an open settings modal so the page is visible", async () => {
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "get_history" ? Promise.resolve([]) : original(command, args));
  await ready(); fireEvent.click(screen.getByRole("button", {name:"設定"})); expect(screen.getByRole("dialog")).toBeTruthy();
  act(() => handlers.get("navigate-page")?.({payload:"history"}));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(await screen.findByRole("heading", {name:"歷史紀錄"})).toBeTruthy();
});
it("f04 history clear rejects a late pending-result response", async () => {
  let finish!: (value: any) => void;
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "get_pending_result" ? new Promise((resolve) => { finish = resolve; }) : original(command, args));
  await ready();
  act(() => { window.dispatchEvent(new CustomEvent("shuotype-history-changed", { detail: { cleared: true } })); });
  await act(async () => { finish({ text: "expired pending", raw: "expired pending", reason: "focus_changed", session: 1 }); });
  expect(screen.queryByText("expired pending")).toBeNull();
});

it.each(["翻譯需要先開啟 AI 整理。", "改寫選取文字需要先開啟「用語音改寫選取的文字」。"])("opens task settings with the supplied explanation: %s", async (notice) => {
  await ready();
  act(() => handlers.get("navigate-page")?.({payload: {page: "polish", focusTarget: "ai", notice} as any}));
  expect(screen.getByRole("dialog")).toBeTruthy();
  expect(screen.getByRole("heading", {name: "ai"})).toBeTruthy();
  expect(screen.getByTestId("settings-focus").textContent).toBe("ai");
  expect(screen.getByText(notice)).toBeTruthy();
  act(() => handlers.get("navigate-page")?.({payload: "settings"}));
  expect(screen.queryByText(notice)).toBeNull();
});

it("capsule card for speech settings opens the speech category with its notice and no focus target", async () => {
  await ready();
  const notice = "ElevenLabs 金鑰無效，請重新貼上。";
  act(() => handlers.get("navigate-page")?.({payload: {page: "speech", focusTarget: "", notice} as any}));
  expect(screen.getByRole("dialog")).toBeTruthy();
  expect(screen.getByRole("heading", {name: "ai"})).toBeTruthy();
  expect(screen.getByTestId("settings-focus").textContent).toBe("");
  expect(screen.getByText(notice)).toBeTruthy();
});
it("a late, older get_status response does not overwrite a newer one", async () => {
  const pending: ((value: any) => void)[] = [];
  invoke.mockImplementation((command) => command === "get_status" ? new Promise((resolve) => { pending.push(resolve); }) : Promise.resolve(null));
  render(<App />);
  // 掛載時發出兩次（初次讀取＋可見時的輪詢起點）。
  await waitFor(() => expect(pending.length).toBeGreaterThanOrEqual(2));
  const base = {input_devices:[],dictation_state:"idle",history_enabled:true,setup_completed:true};
  await act(async () => { pending[pending.length - 1]({ ...base, hotkey: "Fn" }); });
  expect(await screen.findByTestId("home-hotkey")).toBeTruthy();
  expect(screen.getByTestId("home-hotkey").textContent).toBe("Fn");
  await act(async () => { pending[0]({ ...base, hotkey: "Opt+Shift+C" }); });
  expect(screen.getByTestId("home-hotkey").textContent).toBe("Fn");
});
it("not-pasted text is handled by the capsule copy card, not a main-window banner", async () => {
  invoke.mockImplementation(async (command) => command === "get_status" ? {input_devices:[],dictation_state:"idle",history_enabled:true,setup_completed:true}
    : command === "get_pending_result" ? { recovery_id: 9, raw: "保留文字", text: "保留文字", reason: "focus_changed", delivery_id: 1 } : null);
  await ready();
  act(() => handlers.get("dictation-status")?.({payload:{session:1,phase:"finished",outcome:"focus_changed",recovery_available:true} as any}));
  await waitFor(() => expect(invoke.mock.calls.some(([command]) => command === "get_pending_result")).toBe(true));
  expect(screen.queryByText("保留文字")).toBeNull();
  expect(screen.queryByRole("button", {name:"複製結果"})).toBeNull();
});

it.each(["stt_failed", "mic_unavailable", "error"])("%s is shown on the capsule card, not as a main-window banner", async (outcome) => {
  await ready();
  act(() => handlers.get("dictation-status")?.({payload:{session:1,phase:"finished",outcome,recovery_available:false} as any}));
  expect(screen.queryByRole("alert")).toBeNull();
});

it("first launch lands on onboarding and a later poll never pulls the user back", async () => {
  invoke.mockImplementation(async (command) => command === "get_status" ? {input_devices:[],dictation_state:"idle",history_enabled:true,setup_completed:false} : null);
  render(<App />);
  expect(await screen.findByRole("heading", {name:"首次設定頁"})).toBeTruthy();
  expect(screen.getByRole("button", {name:"首頁"})).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:"首頁"}));
  expect(screen.getByRole("heading", {name:"首頁"})).toBeTruthy();
  const polls = invoke.mock.calls.filter(([command]) => command === "get_status").length;
  await act(async () => { handlers.get("delivery-notice")?.({payload:"x"}); });
  await waitFor(() => expect(invoke.mock.calls.filter(([command]) => command === "get_status").length).toBeGreaterThan(polls));
  expect(screen.getByRole("heading", {name:"首頁"})).toBeTruthy();
  expect(screen.queryByRole("heading", {name:"首次設定頁"})).toBeNull();
});
it("a completed setup stays on the home page", async () => {
  await ready();
  expect(screen.queryByRole("heading", {name:"首次設定頁"})).toBeNull();
});
it("Home's setup link opens the first unfinished step", async () => {
  await ready();
  fireEvent.click(await screen.findByRole("button", {name:"首次設定"}));
  expect(screen.getByTestId("setup-step").textContent).toBe("first-unfinished");
});

const readyStatus = { setup_completed: true, accessibility: true, hotkey_active: true, stt_ready: true, dictation_state: "idle", history_enabled: true, input_device: null };
it("sidebar shows nothing when ready and 需要設定 only when Home's readiness says it cannot dictate", async () => {
  invoke.mockImplementation(async (command) => command === "get_status" ? { ...readyStatus, default_input: null, input_devices: [] } : command === "get_history" ? [] : null);
  const { container } = render(<App />);
  // 首頁右欄已有「還不能聽寫」卡片，側欄不重複；換到別頁才出現。
  await screen.findByRole("heading", {name:"首頁"});
  await act(async () => {});
  expect(screen.queryByRole("button", {name:"需要設定"})).toBeNull();
  fireEvent.click(screen.getByRole("button", {name:"歷史紀錄"}));
  const button = await screen.findByRole("button", {name:"需要設定"});
  expect(button.getAttribute("data-tooltip")).toBe("沒有可用的麥克風。");
  expect(container.querySelector(".sidebar-footer .dot")).toBeNull();
  fireEvent.click(button);
  expect(screen.getByTestId("setup-step").textContent).toBe("first-unfinished");
  // 已在首次設定頁就不重複提示。
  expect(screen.queryByRole("button", {name:"需要設定"})).toBeNull();
  cleanup();
  invoke.mockImplementation(async (command) => command === "get_status" ? { ...readyStatus, default_input: "Mic", input_devices: ["Mic"] } : null);
  const second = render(<App />);
  await screen.findByRole("heading", {name:"首頁"});
  expect(second.container.querySelector(".sidebar-setup")).toBeNull();
  expect(second.container.querySelector(".sidebar-footer")?.textContent).not.toMatch(/待命中|錄音中|處理中/);
});
it("an unreadable config is not treated as unfinished setup in the sidebar", async () => {
  invoke.mockImplementation(async (command) => command === "get_status" ? { ...readyStatus, default_input: "Mic", input_devices: ["Mic"], setup_completed: false, config_error: true } : command === "get_history" ? [] : null);
  render(<App />);
  await screen.findByRole("heading", {name:"首頁"});
  fireEvent.click(screen.getByRole("button", {name:"歷史紀錄"}));
  await screen.findByRole("heading", {name:"歷史紀錄"});
  expect(screen.queryByRole("button", {name:"需要設定"})).toBeNull();
});
it("compact sidebar tooltip follows the status while it is hovered", async () => {
  FakeMutationObserver.install();
  vi.spyOn(window, "matchMedia").mockImplementation((query: string) => ({ matches: query === "(max-width: 899px)", media: query, addEventListener: () => {}, removeEventListener: () => {} }) as unknown as MediaQueryList);
  let accessibility = false;
  invoke.mockImplementation(async (command) => command === "get_status" ? { ...readyStatus, default_input: "Mic", input_devices: ["Mic"], accessibility, hotkey_active: false } : command === "get_history" ? [] : null);
  const { container } = render(<App />);
  await screen.findByRole("heading", {name:"首頁"});
  fireEvent.click(screen.getByRole("button", {name:"歷史紀錄"}));
  const item = await screen.findByRole("button", {name:"需要設定"});
  expect(item.getAttribute("data-tooltip")).toBe("需要設定：需要輔助使用權限，快捷鍵才會生效。");
  fireEvent.mouseOver(item);
  expect((await screen.findByRole("tooltip")).textContent).toBe("需要設定：需要輔助使用權限，快捷鍵才會生效。");
  accessibility = true;
  // 歷史頁也聽 dictation-status（測試替身一個事件只記最後一個 handler），改用同樣會重讀狀態的 delivery-notice。
  await act(async () => { handlers.get("delivery-notice")?.({ payload: "x" }); });
  await waitFor(() => expect(item.getAttribute("data-tooltip")).toBe("需要設定：已授權，快捷鍵未開啟。"));
  FakeMutationObserver.notify();
  expect(screen.getByRole("tooltip").textContent).toBe("需要設定：已授權，快捷鍵未開啟。");
  expect(container.querySelector(".sidebar-setup")).toBe(item);
  expect(item.getAttribute("aria-description")).toBeNull();
});
