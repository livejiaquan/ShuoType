import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { MicLevel, Status } from "../types";
import Settings from "./Settings";
import History from "./History";
import { version } from "../../package.json";
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
afterEach(() => { cleanup(); invoke.mockReset(); });

it("saves sound and startup toggles and confirms no-retention deletion", async () => {
  invoke.mockImplementation(async (command: string) => {
    if (command === "get_llm_config") return { provider: "off", polish_mode: "raw", effective_mode: "raw", local_only: true };
    if (command === "list_models" || command === "list_builtin_llms" || command === "get_dictionary") return [];
    return null;
  });
  const status = { setup_completed: true, accessibility: true, hotkey_active: true, stt_ready: true, context_enabled: true, history_enabled: true, history_retention: "forever", input_devices: [], dictation_state: "idle", hotkey: "Opt+Shift+C", paste_last_hotkey: "Ctrl+Cmd+V", revert_raw_hotkey: "Ctrl+Cmd+Z", autostart: false, mute_while_recording: true, recording_sounds: true } as unknown as Status;
  const mic = { level: 0, active: false } as MicLevel;
  const renderSettings = () => <Settings textSize={16} onTextSizeChange={vi.fn()} status={status} mic={mic} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />;
  render(renderSettings());
  fireEvent.click(screen.getByRole("switch", { name: "開機啟動" }));
  fireEvent.click(screen.getByRole("switch", { name: "錄音時靜音" }));
  fireEvent.click(screen.getByRole("switch", { name: "開始與結束音效" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_autostart", { enabled: true }));
  expect(invoke).toHaveBeenCalledWith("set_recording_feedback", { key: "mute_while_recording", enabled: false });
  expect(invoke).toHaveBeenCalledWith("set_recording_feedback", { key: "recording_sounds", enabled: false });
  fireEvent.click(screen.getByRole("button", { name: "隱私與資料" }));
  fireEvent.click(screen.getByRole("switch", { name: "保存本機歷史" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_history_enabled", { enabled: false }));
  expect(invoke).not.toHaveBeenCalledWith("set_history_retention", expect.anything());
  fireEvent.change(screen.getByRole("combobox", { name: "歷史保留期限" }), { target: { value: "none" } });
  expect(invoke).not.toHaveBeenCalledWith("set_history_retention", expect.anything());
  fireEvent.click(screen.getByRole("button", { name: "清除並不保留" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_history_retention", { value: "none", confirmedClear: true }));
});

it("clears a toggle's error once a retry succeeds", async () => {
  let fail = true;
  invoke.mockImplementation(async (command: string) => {
    if (command === "get_llm_config") return { provider: "off", polish_mode: "raw", effective_mode: "raw", local_only: true };
    if (command === "list_models" || command === "list_builtin_llms" || command === "get_dictionary") return [];
    if (command === "set_autostart" && fail) throw "無法變更登入項目";
    return null;
  });
  const status = { setup_completed: true, accessibility: true, hotkey_active: true, stt_ready: true, context_enabled: true, history_enabled: true, history_retention: "forever", input_devices: [], dictation_state: "idle", hotkey: "Opt+Shift+C", autostart: false } as unknown as Status;
  render(<Settings textSize={16} onTextSizeChange={vi.fn()} status={status} mic={{ level: 0, active: false } as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
  fireEvent.click(screen.getByRole("switch", { name: "開機啟動" }));
  expect((await screen.findByRole("alert")).textContent).toBe("無法變更登入項目");
  fail = false;
  fireEvent.click(screen.getByRole("switch", { name: "開機啟動" }));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

it("confirms shortening the retention with the number of records it would delete", async () => {
  let toPrune = 12;
  invoke.mockImplementation(async (command: string) => {
    if (command === "get_llm_config") return { provider: "off", polish_mode: "raw", effective_mode: "raw", local_only: true };
    if (command === "list_models" || command === "list_builtin_llms" || command === "get_dictionary") return [];
    if (command === "count_history_to_prune") return toPrune;
    return null;
  });
  const status = { setup_completed: true, accessibility: true, hotkey_active: true, stt_ready: true, context_enabled: true, history_enabled: true, history_retention: "30d", input_devices: [], dictation_state: "idle", hotkey: "Opt+Shift+C" } as unknown as Status;
  render(<Settings textSize={16} onTextSizeChange={vi.fn()} status={status} mic={{ level: 0, active: false } as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "隱私與資料" }));
  const select = screen.getByRole("combobox", { name: "歷史保留期限" });
  // 延長期限不會刪東西：直接存。
  fireEvent.change(select, { target: { value: "forever" } });
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_history_retention", { value: "forever", confirmedClear: false }));
  invoke.mockClear();
  fireEvent.change(select, { target: { value: "24h" } });
  const dialog = await screen.findByRole("alertdialog", { name: "確認縮短保留期限" });
  expect(dialog.textContent).toContain("12 筆超過期限的歷史紀錄");
  expect(invoke).toHaveBeenCalledWith("count_history_to_prune", { value: "24h" });
  expect(invoke).not.toHaveBeenCalledWith("set_history_retention", expect.anything());
  fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
  expect(screen.queryByRole("alertdialog")).toBeNull();
  fireEvent.change(select, { target: { value: "24h" } });
  fireEvent.click(await screen.findByRole("button", { name: "刪除並改為 24 小時" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_history_retention", { value: "24h", confirmedClear: false }));
  // 沒有會被刪的紀錄：不必確認。
  toPrune = 0; invoke.mockClear();
  fireEvent.change(select, { target: { value: "7d" } });
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_history_retention", { value: "7d", confirmedClear: false }));
  expect(screen.queryByRole("alertdialog")).toBeNull();
});

it("opens all four categories, embeds the notice source and focuses the requested learning control", async () => {
  invoke.mockImplementation(async (command: string) => {
    if (command === "get_llm_config") return {provider:"off",polish_mode:"raw",effective_mode:"raw",local_only:true};
    if (["list_models","list_builtin_llms","get_dictionary"].includes(command)) return [];
    if (command === "get_edit_learning") return {enabled:false,terms:[]};
    return null;
  });
  const status = {input_devices:[],dictation_state:"idle",stt_provider:"local",history_enabled:true,hotkey:"F5"} as unknown as Status;
  const handled = vi.fn();
  render(<Settings initialSection="privacy" textSize={100} onTextSizeChange={vi.fn()} status={status} mic={{active:false,level:0} as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget="learning" onFocusTargetHandled={handled} />);
  await waitFor(() => expect(handled).toHaveBeenCalled());
  expect(document.activeElement).toBe(screen.getByRole("switch", {name:"從你的修正學習"}));
  expect(screen.getByRole("heading", {name:"隱私與資料",level:1})).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:"一般"}));
  expect(screen.getByRole("button", {name:"聽寫快捷鍵"})).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:"隱私與資料"}));
  expect(await screen.findByRole("switch", {name:"從你的修正學習"})).toBeTruthy();
  expect(screen.getByRole("heading", {name:"畫面詞彙"})).toBeTruthy();
  expect(screen.getByRole("switch", {name:"畫面詞彙"})).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:"關於"}));
  expect(screen.getByText(`v${version}`)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:/開源授權/}));
  expect(screen.getByText(/Copyright \(c\) 2025 OpenTypeless Contributors/)).toBeTruthy();
});

it("opens context preview only on request and clears memory; empty state disables view", async () => {
  invoke.mockImplementation(async (cmd) => cmd === "get_context_audit" ? {app_name:"Fixture",text:"App: Fixture\nVisible: Synthetic context only",fields:{app:"Fixture",window:"",around_cursor:"",selected:"chosen words",visible:"Synthetic context only"}} : cmd === "get_llm_config" ? {provider:"off",polish_mode:"raw"} : cmd === "list_models" ? [] : cmd === "get_edit_learning" ? {enabled:false,terms:[]} : null);
  render(<Settings initialSection="privacy" textSize={100} onTextSizeChange={vi.fn()} status={{input_devices:[],dictation_state:"idle",context_enabled:true,history_enabled:true} as unknown as Status} mic={{active:false,level:0} as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
  const view=await screen.findByRole("button",{name:"查看"});
  await waitFor(() => expect((view as HTMLButtonElement).disabled).toBe(false));
  expect(screen.queryByText("Synthetic context only")).toBeNull(); fireEvent.click(view); expect(screen.getByText("Synthetic context only")).toBeTruthy();
  expect(screen.getByText("選取的文字").nextElementSibling?.textContent).toBe("chosen words");
  expect(view.textContent).toBe("收起"); expect(view.getAttribute("aria-expanded")).toBe("true");
  fireEvent.click(screen.getByRole("button",{name:"清除"}));
  await waitFor(() => expect((view as HTMLButtonElement).disabled).toBe(true));
  expect(invoke).toHaveBeenCalledWith("clear_context_audit"); expect(screen.getByText("這次執行還沒有讀過畫面。")).toBeTruthy();
  expect(screen.queryByText("敏感 App")).toBeNull(); expect(screen.queryByLabelText("搜尋學到的詞彙")).toBeNull();
});

const renderPrivacy = (status: Record<string, unknown>) => render(<Settings initialSection="privacy" textSize={100} onTextSizeChange={vi.fn()} status={{input_devices:[],dictation_state:"idle",history_enabled:true,...status} as unknown as Status} mic={{active:false,level:0} as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
it("shows the last read screen with Chinese labels and Esc only collapses it", async () => {
  // 游標附近的內容自己就有一行像「Window: …」：照欄位顯示，不會被當成視窗標題。
  const fields = {app:"Safari",window:"docs",around_cursor:"alpha\nWindow: not a title",selected:"",visible:"beta"};
  invoke.mockImplementation(async (cmd) => cmd === "get_context_audit" ? {app_name:"Safari",text:"App: Safari\nWindow: docs\nEditing(around cursor): alpha\nWindow: not a title\nVisible: beta",fields} : cmd === "get_llm_config" ? {provider:"off",polish_mode:"raw"} : cmd === "list_models" ? [] : cmd === "get_edit_learning" ? {enabled:false} : null);
  const outer = vi.fn();
  render(<div onKeyDown={outer}><Settings initialSection="privacy" textSize={100} onTextSizeChange={vi.fn()} status={{input_devices:[],dictation_state:"idle",context_enabled:true,history_enabled:true} as unknown as Status} mic={{active:false,level:0} as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} /></div>);
  const view = await screen.findByRole("button",{name:"查看"});
  await waitFor(() => expect((view as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(view);
  const rows = [...document.querySelectorAll(".context-audit-text dt")].map((label) => [label.textContent, label.nextElementSibling?.textContent]);
  expect(rows).toEqual([["App","Safari"],["視窗","docs"],["游標附近","alpha\nWindow: not a title"],["畫面上的文字","beta"]]);
  expect(screen.queryByText("選取的文字")).toBeNull();
  fireEvent.keyDown(view, {key:"Escape"});
  expect(document.querySelector(".context-audit-text")).toBeNull();
  expect(view.textContent).toBe("查看"); expect(document.activeElement).toBe(view);
  expect(outer).not.toHaveBeenCalled();
  // 收起之後的 Esc 照常往外傳（交給設定視窗關閉）。
  fireEvent.keyDown(view, {key:"Escape"});
  expect(outer).toHaveBeenCalledTimes(1);
});
it("privacy keeps only screen vocabulary and history sections, and says plainly when screen reading is off", async () => {
  invoke.mockImplementation(async (cmd) => cmd === "get_llm_config" ? {provider:"off",polish_mode:"raw"} : cmd === "list_models" ? [] : cmd === "get_edit_learning" ? {enabled:false} : null);
  renderPrivacy({context_enabled:false});
  await screen.findByRole("switch",{name:"從你的修正學習"});
  expect(screen.getAllByRole("heading",{level:2}).map((heading) => heading.textContent)).toEqual(["畫面詞彙","歷史與學習"]);
  expect(screen.queryByLabelText("資料去向")).toBeNull();
  expect(screen.getByText("已關閉，ShuoType 不會讀取畫面。")).toBeTruthy();
  expect(screen.queryByText("上一次讀到的內容")).toBeNull();
  expect(screen.queryByText("這次執行還沒有讀過畫面。")).toBeNull();
});

it("defaults typing hint on, saves disabling, and reports save failures", async () => {
  invoke.mockImplementation(async (command: string) => {
    if (command === "get_llm_config") return { provider: "off", polish_mode: "raw" };
    if (["list_models", "list_builtin_llms", "get_dictionary"].includes(command)) return [];
    return null;
  });
  const refresh = vi.fn();
  const props = { textSize: 100, onTextSizeChange: vi.fn(), status: { input_devices: [], dictation_state: "idle", hotkey: "fn" } as unknown as Status, mic: { active: false, level: 0 } as MicLevel, progress: null, onDownloadStart: vi.fn(), refresh, onToast: vi.fn(), onOpenSetup: vi.fn(), focusTarget: null, onFocusTargetHandled: vi.fn() };
  const { rerender } = render(<Settings {...props} />);
  const toggle = screen.getByRole("switch", { name: "打字時提醒用語音" }) as HTMLInputElement;
  expect(toggle.checked).toBe(true);
  expect(screen.getByText("打字較多時提醒你改用快捷鍵說話；只計按鍵次數，不記錄內容。")).toBeTruthy();
  fireEvent.click(toggle);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_typing_hint_enabled", { enabled: false }));
  await waitFor(() => expect(refresh).toHaveBeenCalled());
  rerender(<Settings {...props} status={{ ...props.status, typing_hint_enabled: false } as Status} />);
  expect(toggle.checked).toBe(false);
  invoke.mockRejectedValueOnce(new Error("儲存失敗"));
  fireEvent.click(toggle);
  expect(await screen.findByText(/儲存失敗/)).toBeTruthy();
  expect(toggle.checked).toBe(false);
});

it("f04 clears mounted history when privacy settings successfully delete retention", async () => {
  let cleared = false;
  invoke.mockImplementation(async (command: string) => {
    if (command === "get_history") return cleared ? [] : [{ ts: "2026-10-17T10:00:00+08:00", text: "待清除的合成歷史", raw: "合成原文", status: "pasted", duration_s: 1 }];
    if (command === "get_recordings") return { entries: [], provider: "local", history_enabled: true, running_id: null };
    if (command === "set_history_retention") { cleared = true; return null; }
    if (command === "get_llm_config") return { provider: "off", polish_mode: "raw", effective_mode: "raw", local_only: true };
    if (["list_models", "list_builtin_llms", "get_dictionary"].includes(command)) return [];
    return null;
  });
  render(<><History historyEnabled onCopied={vi.fn()} /><section aria-label="測試設定"><Settings initialSection="privacy" textSize={100} onTextSizeChange={vi.fn()} status={{ input_devices: [], dictation_state: "idle", history_enabled: true, history_retention: "forever" } as unknown as Status} mic={{ active: false, level: 0 } as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} /></section></>);
  await screen.findByText("待清除的合成歷史");
  const settings = within(screen.getByRole("region", { name: "測試設定" }));
  fireEvent.change(settings.getByLabelText("歷史保留期限"), { target: { value: "none" } });
  fireEvent.click(settings.getByRole("button", { name: "清除並不保留" }));
  await waitFor(() => expect(screen.queryByText("待清除的合成歷史")).toBeNull());
});

it("about page opens the project page through the backend from a single link row", async () => {
  invoke.mockImplementation(async (command: string) => {
    if (command === "get_llm_config") return { provider: "off", polish_mode: "raw", effective_mode: "raw", local_only: true };
    if (command === "list_models" || command === "list_builtin_llms" || command === "get_dictionary") return [];
    if (command === "check_for_update") return { current: "0.1.0", latest: null, newer: false, skipped: false, enabled: false, error: null };
    return null;
  });
  const toast = vi.fn();
  render(<Settings initialSection="about" textSize={100} onTextSizeChange={vi.fn()} status={{ input_devices: [], dictation_state: "idle", context_enabled: true, history_enabled: true } as unknown as Status} mic={{ active: false, level: 0 } as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={toast} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: /GitHub 專案頁/ }));
  expect(invoke).toHaveBeenCalledWith("open_project_page");
  expect(screen.queryByRole("button", { name: "複製網址" })).toBeNull();
  expect(screen.getByRole("heading", { name: "ShuoType" })).toBeTruthy();
});
it("shows the ranked microphone as not connected and names the device actually used", async () => {
  invoke.mockImplementation(async (command: string) => {
    if (command === "get_llm_config") return { provider: "off", polish_mode: "raw", effective_mode: "raw", local_only: true };
    if (command === "list_models" || command === "list_builtin_llms" || command === "get_dictionary") return [];
    return null;
  });
  const microphones = { ranking: ["Wireless Mic Rx", "auto"], devices: [{ name: "MacBook Air Microphone", kind: "built_in", ambiguous: false }], current_item: "auto", current_device: "MacBook Air Microphone" };
  const status = { input_device: "Wireless Mic Rx", default_input: "MacBook Air Microphone", input_devices: ["MacBook Air Microphone"], microphones, dictation_state: "idle", hotkey: "fn" } as unknown as Status;
  render(<Settings textSize={100} onTextSizeChange={vi.fn()} status={status} mic={{ active: false, level: 0 } as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
  const row = screen.getByText("Wireless Mic Rx 未連接，改用 MacBook Air Microphone");
  expect(row.className).toContain("warn");
  expect(screen.getByRole("button", { name: "更改…" })).toBeTruthy();
  expect(screen.queryByText("麥克風測試")).toBeNull();
});
it("general page: hotkeys, audio, system, with the setup re-check as the last row", async () => {
  invoke.mockImplementation(async (cmd) => cmd === "get_llm_config" ? {provider:"off",polish_mode:"raw"} : cmd === "list_models" ? [] : null);
  const status = { setup_completed: true, accessibility: true, hotkey_active: true, stt_ready: true, model_present: true, stt_provider: "local", input_devices: [], dictation_state: "idle", hotkey: "F5", history_enabled: true } as unknown as Status;
  const { container } = render(<Settings textSize={100} onTextSizeChange={vi.fn()} status={status} mic={{active:false,level:0} as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_llm_config"));
  expect(screen.getAllByRole("heading",{level:2}).map((heading) => heading.textContent)).toEqual(["快捷鍵","音訊","系統"]);
  const labels = [...container.querySelectorAll(".row-label")].map((node) => node.textContent);
  expect(labels[labels.length - 1]).toBe("重新檢查聽寫設定");
  expect(labels.indexOf("翻譯目標語言")).toBe(labels.indexOf("翻譯") + 1);
});
