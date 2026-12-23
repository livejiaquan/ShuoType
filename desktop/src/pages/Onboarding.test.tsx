import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { MicLevel, Status } from "../types";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import Onboarding from "./Onboarding";
import { TEST_GUIDE_VIEW } from "../components/ProviderGuide.fixture";
afterEach(cleanup);
const base: Status = { model_id: "small", model_label: "Small", model_present: false, accessibility: true, hotkey_active: true, input_device: null, default_input: "Mic", input_devices: ["Mic"], dictation_state: "idle", context_enabled: true, hotkey: "Fn", setup_completed: false, successful_pastes_this_launch: 0, history_enabled: true, mic_test_passed_this_launch: true };
const mic: MicLevel = { level: 0, active: false, generation: 0, passed: false, timed_out: false };
function mount(status: Partial<Status> = {}, currentMic = mic) {
  const done = vi.fn();
  render(<Onboarding status={{ ...base, ...status }} mic={currentMic} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onDone={done} />);
  return { done };
}
beforeEach(() => { invoke.mockReset(); invoke.mockImplementation(async (cmd) => cmd === "get_stt_services" ? { active: "local", services: [], failover_ack: true, last_error: null, ...TEST_GUIDE_VIEW } : null); });
describe("service-first onboarding", () => {
  it("offers cloud and local routes without making LLM or a download mandatory", async () => {
    mount();
    // 「加入雲端服務」打開比較各家免費額度的面板。
    fireEvent.click(await screen.findByRole("button", { name: /加入雲端服務/ }));
    const dialog = screen.getByRole("dialog", { name: "加入雲端服務" });
    expect(dialog.textContent).toContain("Google Gemini");
    expect(dialog.textContent).toContain("ElevenLabs");
    fireEvent(dialog, new Event("cancel", { cancelable: true }));
    expect(screen.queryByRole("dialog")).toBeNull();
    // 沒有雲端服務、模型也還沒下載：本機列預設展開，新手不必先猜要點哪一列。
    expect(screen.getByRole("button", { name: "收合 本機模型設定" })).toBeTruthy();
    expect(screen.queryByText("Codex")).toBeNull();
    expect(screen.getByRole("region", { name: "準備本機模型" })).toBeTruthy();
    expect(invoke.mock.calls.some(([command]) => command === "download_model")).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: /4 試說一句/ }));
    expect((screen.getByRole("button", { name: "下一步：AI 整理（選用）" }) as HTMLButtonElement).disabled).toBe(true);
  });
  it("cloud readiness bypasses the local model but still requires a real dictation", () => {
    mount({ stt_provider: "elevenlabs", stt_ready: true, stt_label: "ElevenLabs · Scribe v2" });
    expect(screen.queryByLabelText("API key")).toBeNull();
    expect(screen.getByText("準備好了，等你完成第一次聽寫。")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /4 試說一句/ }));
    // 還沒聽寫過：往前只有「略過」一顆，不另放停用的「下一步」。
    expect(screen.queryByRole("button", { name: "下一步：AI 整理（選用）" })).toBeNull();
    expect(screen.getByRole("button", { name: "略過，稍後再試" })).toBeTruthy();
  });
  it("allows completing cloud setup only after microphone, permission and paste checks", () => {
    const done = vi.fn();
    const view = (pastes: number) => <Onboarding status={{ ...base, stt_ready: true, successful_pastes_this_launch: pastes }} mic={mic} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onDone={done} />;
    const { rerender } = render(view(0));
    rerender(view(1));
    expect(screen.queryByRole("button", { name: "下一步：AI 整理（選用）" })).toBeNull();
    fireEvent.click(screen.getByLabelText("我確認文字已出現在輸入框"));
    fireEvent.click(screen.getByRole("button", { name: "下一步：AI 整理（選用）" }));
    expect(screen.getByRole("region", { name: "第 5 步：AI 整理（選用）" })).toBeTruthy();
    // 整理可跳過：不開啟也能完成首次設定。
    fireEvent.click(screen.getByRole("button", { name: "完成首次設定" }));
    expect(done).toHaveBeenCalledWith(false);
  });
  it("does not mistake an audio level or a saved key for completed setup", () => {
    mount({ stt_ready: false, mic_test_passed_this_launch: false, successful_pastes_this_launch: 1 }, { ...mic, active: true, level: 0.8 });
    fireEvent.click(screen.getByRole("button", { name: /4 試說一句/ }));
    expect((screen.getByRole("button", { name: "下一步：AI 整理（選用）" }) as HTMLButtonElement).disabled).toBe(true);
  });
});
describe("fn dictation key", () => {
  it("tells fn users to turn off the 🌐 key action and opens Keyboard settings", async () => {
    mount({ stt_ready: true });
    const note = screen.getByRole("note", { name: "fn 鍵提醒" });
    expect(note.textContent).toContain("「按下 🌐 鍵時」改成「不執行任何動作」");
    fireEvent.click(screen.getByRole("button", { name: "打開鍵盤設定" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("open_keyboard_settings"));
  });
  it("hides the 🌐 key reminder when the dictation key is not fn", () => {
    mount({ stt_ready: true, hotkey: "Opt+Shift+C" });
    expect(screen.getByRole("region", { name: "第 4 步：試說一句" })).toBeTruthy();
    expect(screen.queryByRole("note", { name: "fn 鍵提醒" })).toBeNull();
  });
});
describe("step 4 without a working fn key", () => {
  it("lets the user change the dictation hotkey right in the practice step", async () => {
    mount({ stt_ready: true });
    const step = screen.getByRole("region", { name: "第 4 步：試說一句" });
    expect(step.textContent).toContain("外接鍵盤可能沒有 fn 鍵");
    // 只放聽寫鍵，不放翻譯語言等其他設定。
    expect(screen.getByRole("button", { name: "聽寫快捷鍵" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "翻譯快捷鍵" })).toBeNull();
    expect(screen.queryByLabelText("翻譯目標語言")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "聽寫快捷鍵預設" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "右 Option" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_action_hotkey", { action: "hotkey", combo: "OptRight" }));
  });
  it("can skip the practice and still finish setup, telling the backend it was skipped", () => {
    const { done } = mount({ stt_ready: true });
    fireEvent.click(screen.getByRole("button", { name: "略過，稍後再試" }));
    expect(screen.getByRole("region", { name: "第 5 步：AI 整理（選用）" })).toBeTruthy();
    expect(screen.getByRole("button", { name: /4 試說一句/ }).textContent).toContain("已略過");
    fireEvent.click(screen.getByRole("button", { name: "完成首次設定" }));
    expect(done).toHaveBeenCalledWith(true);
  });
  it("does not offer skipping before the first three steps are done", () => {
    mount({ stt_ready: false });
    fireEvent.click(screen.getByRole("button", { name: /4 試說一句/ }));
    expect(screen.queryByRole("button", { name: "略過，稍後再試" })).toBeNull();
  });
});
describe("practice box on step 4", () => {
  const practiceCalls = () => invoke.mock.calls.filter(([command]) => command === "set_practice_target").map(([, args]) => args);
  const step4 = (status: Partial<Status>) => <Onboarding status={{ ...base, stt_ready: true, ...status }} mic={mic} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onDone={vi.fn()} />;
  it("opens the paste exception only while the practice box has focus", async () => {
    mount({ stt_ready: true });
    const box = screen.getByRole("textbox", { name: "練習輸入框" });
    fireEvent.focus(box);
    await waitFor(() => expect(practiceCalls()).toEqual([{ active: true }]));
    fireEvent.blur(box);
    await waitFor(() => expect(practiceCalls()).toEqual([{ active: true }, { active: false }]));
  });
  it("refreshes the flag while focused so the backend timeout does not lapse", () => {
    vi.useFakeTimers();
    try {
      mount({ stt_ready: true });
      fireEvent.focus(screen.getByRole("textbox", { name: "練習輸入框" }));
      vi.advanceTimersByTime(41_000);
      expect(practiceCalls()).toEqual([{ active: true }, { active: true }, { active: true }]);
      fireEvent.blur(screen.getByRole("textbox", { name: "練習輸入框" }));
      vi.advanceTimersByTime(60_000);
      expect(practiceCalls().slice(-1)[0]).toEqual({ active: false });
      expect(practiceCalls()).toHaveLength(4);
    } finally { vi.useRealTimers(); }
  });
  it("completes the step automatically once a dictation lands in the box", () => {
    const { rerender } = render(step4({}));
    const next = () => screen.getByRole("button", { name: "下一步：AI 整理（選用）" }) as HTMLButtonElement;
    const hasNext = () => screen.queryByRole("button", { name: "下一步：AI 整理（選用）" }) !== null;
    expect(hasNext()).toBe(false);
    const box = screen.getByRole("textbox", { name: "練習輸入框" });
    fireEvent.focus(box);
    fireEvent.change(box, { target: { value: "明天下午三點開會" } });
    // 文字出現但後端還沒回報成功貼上：不算完成（手打不算）。
    expect(hasNext()).toBe(false);
    rerender(step4({ successful_pastes_this_launch: 1 }));
    expect(screen.getByText("成功了，文字已貼進練習框。")).toBeTruthy();
    expect(screen.queryByLabelText("我確認文字已出現在輸入框")).toBeNull();
    expect(next().disabled).toBe(false);
    expect(screen.getByRole("button", { name: /4 試說一句/ }).className).toBe("current");
    expect(screen.getByRole("button", { name: /4 試說一句/ }).textContent).toContain("已完成");
  });
  it("does not count a paste that happened before reaching the step", () => {
    const { rerender } = render(step4({ successful_pastes_this_launch: 2 }));
    // 空框、只有進來之前的貼上：不可說「已送出貼上」，也不給確認勾選。
    expect(screen.queryByText("ShuoType 已送出貼上，請確認輸入框內的結果。")).toBeNull();
    expect(screen.queryByLabelText("我確認文字已出現在輸入框")).toBeNull();
    expect(screen.getByText("準備好了，等你完成第一次聽寫。")).toBeTruthy();
    fireEvent.change(screen.getByRole("textbox", { name: "練習輸入框" }), { target: { value: "手打的字" } });
    expect(screen.queryByRole("button", { name: "下一步：AI 整理（選用）" })).toBeNull();
    expect(screen.queryByText("成功了，文字已貼進練習框。")).toBeNull();
    // 進到這一步之後的貼上（例如在 TextEdit 試）才給提示與勾選。
    fireEvent.change(screen.getByRole("textbox", { name: "練習輸入框" }), { target: { value: "" } });
    rerender(step4({ successful_pastes_this_launch: 3 }));
    expect(screen.getByText("ShuoType 已送出貼上，請確認輸入框內的結果。")).toBeTruthy();
    expect(screen.getByLabelText("我確認文字已出現在輸入框")).toBeTruthy();
  });
  it("keeps TextEdit as a secondary route with manual confirmation", async () => {
    mount({ stt_ready: true });
    // 疑難排解預設收起，只留一句指示、練習框和狀態句。
    const trouble = screen.getByText("按了沒反應？").closest("details")!;
    expect(trouble.open).toBe(false);
    fireEvent.click(screen.getByText("按了沒反應？"));
    expect(trouble.open).toBe(true);
    expect(within(trouble).getByText("也可以在其他 App 試試看。")).toBeTruthy();
    expect(within(trouble).getByText("聽寫快捷鍵")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "打開 TextEdit" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("open_dictation_practice", undefined));
  });
  it("closes the exception when leaving the step or unmounting", async () => {
    const first = render(step4({}));
    fireEvent.focus(screen.getByRole("textbox", { name: "練習輸入框" }));
    fireEvent.click(screen.getByRole("button", { name: "上一步" }));
    await waitFor(() => expect(practiceCalls().slice(-1)[0]).toEqual({ active: false }));
    expect(screen.queryByRole("textbox", { name: "練習輸入框" })).toBeNull();
    first.unmount();
    invoke.mockClear();
    const second = render(step4({}));
    fireEvent.focus(screen.getByRole("textbox", { name: "練習輸入框" }));
    second.unmount();
    await waitFor(() => expect(practiceCalls()).toEqual([{ active: true }, { active: false }]));
  });
});

it("shows one task at a time and lets the user return to completed steps", async () => {
  mount({ stt_ready: true, accessibility: false, hotkey_active: false });
  expect(screen.getByRole("region", { name: "第 2 步：允許貼上" })).toBeTruthy();
  expect(screen.queryByLabelText("麥克風輸入裝置")).toBeNull();
  expect(screen.queryByLabelText("API key")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: /1 選擇服務/ }));
  await screen.findByRole("button", { name: /加入雲端服務/ });
  expect(screen.queryByRole("button", { name: "打開系統設定" })).toBeNull();
});

it("reuses the settings microphone row and calls the retry after a timeout 再測一次", () => {
  const microphones = { ranking: ["auto"], devices: [{ name: "Mic", kind: "built_in", ambiguous: false }], current_item: "auto", current_device: "Mic" };
  mount({ stt_ready: true, mic_test_passed_this_launch: false, microphones } as Partial<Status>, { ...mic, timed_out: true });
  expect(screen.getByRole("region", { name: "第 3 步：確認收音" })).toBeTruthy();
  // 與設定頁同一個麥克風列：一行目前用哪一支＋「更改…」，不再有另一套原生下拉選單。
  expect(screen.queryByRole("combobox")).toBeNull();
  expect(screen.getByText("自動（目前：Mic）")).toBeTruthy();
  expect(screen.getByRole("button", { name: "更改…" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "再測一次" })).toBeTruthy();
  expect(screen.getByText("還沒收到足夠音量，請檢查輸入裝置與麥克風權限後再試。").classList.contains("setup-mic-timeout")).toBe(true);
});

it("names the current step in one line for narrow layouts", () => {
  mount({ stt_ready: true, mic_test_passed_this_launch: false });
  expect(document.querySelector(".onboarding-step-compact")?.textContent).toBe("第 3 / 5 步：確認收音");
});

it("shows denied microphone permission instead of suggesting a quiet microphone", () => {
  mount({ stt_ready: true, microphone_permission: "denied" });
  expect(screen.getByRole("region", { name: "第 3 步：確認收音" })).toBeTruthy();
  expect(screen.getByText(/macOS 尚未允許目前這個 ShuoType 收音/)).toBeTruthy();
  expect((screen.getByRole("button", { name: "開始測試" }) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.queryByText("收音正常，可以繼續。")).toBeNull();
});

it("requests OS permission separately before starting capture", async () => {
  mount({ stt_ready: true, microphone_permission: "not_determined", mic_test_passed_this_launch: false });
  fireEvent.click(screen.getByRole("button", { name: "允許麥克風" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("request_microphone_permission", undefined));
  expect(invoke.mock.calls.some(([command]) => command === "mic_test_start")).toBe(false);
});

it("shows the actual Gemini service and offers Gemini in the first step", async () => {
  invoke.mockImplementation(async (cmd) => {
    if (cmd === "get_stt_services") return { active: "gemini", failover_ack: true, last_error: null, services: [{ id: "gemini", name: "Google Gemini", model_label: "Gemini 3.5 Flash-Lite", enabled: true, has_key: true, consented: true, models: [], health: null }] };
    return null;
  });
  mount({ stt_provider: "gemini", stt_ready: true, stt_label: "Google Gemini · Gemini 3.5 Flash-Lite" });
  fireEvent.click(screen.getByRole("button", { name: /1 選擇服務/ }));
  expect(((await screen.findByRole("switch", { name: "開啟 Google Gemini" })) as HTMLInputElement).checked).toBe(true);
  expect(document.querySelector(".svc-card")?.textContent).toContain("Google Gemini");
  expect(screen.queryByText(/本機 · Small/)).toBeNull();
  expect(screen.queryByRole("region", { name: "準備本機備用模型" })?.closest("[inert]")).toBeTruthy();
});

describe("jumping straight to step 5", () => {
  it("says which steps are still missing next to the disabled finish button", () => {
    mount({ accessibility: false, hotkey_active: false, mic_test_passed_this_launch: false });
    fireEvent.click(screen.getByRole("button", { name: /5 AI 整理（選用）/ }));
    expect((screen.getByRole("button", { name: "完成首次設定" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByText("先完成第 1、2、3、4 步，才能完成首次設定。")).toBeTruthy();
    expect(screen.queryByText("5 / 5")).toBeNull();
  });
  it("counts jumping past an untried step 4 as skipping it, so finishing is not a dead end", () => {
    const done = vi.fn();
    render(<Onboarding status={{ ...base, stt_ready: true, successful_pastes_this_launch: 1 }} mic={mic} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onDone={done} />);
    fireEvent.click(screen.getByRole("button", { name: /5 AI 整理（選用）/ }));
    expect(screen.queryByText("先完成第 4 步，才能完成首次設定。")).toBeNull();
    expect(screen.getByRole("button", { name: /4 試說一句/ }).textContent).toContain("已略過");
    fireEvent.click(screen.getByRole("button", { name: "完成首次設定" }));
    expect(done).toHaveBeenCalledWith(true);
  });
  it("shows plain progress once finishing is allowed", () => {
    mount({ stt_ready: true, setup_completed: true });
    fireEvent.click(screen.getByRole("button", { name: /5 AI 整理（選用）/ }));
    expect(screen.getByText("5 / 5")).toBeTruthy();
  });
});

describe("microphone step", () => {
  const micStarts = () => invoke.mock.calls.filter(([command]) => command === "mic_test_start").length;
  const render3 = (status: Partial<Status>) => <Onboarding status={{ ...base, stt_ready: true, mic_test_passed_this_launch: false, ...status }} mic={mic} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onDone={vi.fn()} />;
  it("opening straight to practice (Home 試說一句) does not restart the microphone test", async () => {
    // 收音通過紀錄每次啟動都會重置；從首頁進來不可落到第 3 步而自動開始收音。
    render(<Onboarding initialStep={3} status={{ ...base, stt_ready: true, setup_completed: true, mic_test_passed_this_launch: false }} mic={mic} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onDone={vi.fn()} />);
    expect(screen.getByRole("region", { name: "第 4 步：試說一句" })).toBeTruthy();
    expect(screen.getByLabelText("練習輸入框")).toBeTruthy();
    expect(screen.getByText("準備好了，等你完成第一次聽寫。")).toBeTruthy();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(micStarts()).toBe(0);
  });
  it("starts the level test on entering, only once", async () => {
    const { rerender } = render(render3({}));
    expect(screen.getByRole("region", { name: "第 3 步：確認收音" })).toBeTruthy();
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("mic_test_start", undefined));
    rerender(render3({}));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(micStarts()).toBe(1);
    expect(screen.queryByText(/按「開始測試」/)).toBeNull();
  });
  it("waits for an active dictation and starts once it is idle", async () => {
    const { rerender } = render(render3({ dictation_state: "recording" }));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(micStarts()).toBe(0);
    rerender(render3({}));
    await waitFor(() => expect(micStarts()).toBe(1));
  });
  it("starts after the permission is granted, and not while blocked", async () => {
    const { rerender } = render(render3({ microphone_permission: "not_determined" }));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(micStarts()).toBe(0);
    rerender(render3({ microphone_permission: "authorized" }));
    await waitFor(() => expect(micStarts()).toBe(1));
  });
  it("does not retest a passed microphone when returning to the step", async () => {
    mount({ stt_ready: true, successful_pastes_this_launch: 1 });
    fireEvent.click(screen.getByRole("button", { name: /3 確認收音/ }));
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(micStarts()).toBe(0);
  });
  it("stops the running test when leaving the step", async () => {
    mount({ stt_ready: true, mic_test_passed_this_launch: false }, { ...mic, active: true });
    fireEvent.click(screen.getByRole("button", { name: "上一步" }));
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("mic_test_stop", undefined));
  });
  it("an earlier pass does not count once the last microphone is unplugged", async () => {
    const unplugged = { stt_ready: true, mic_test_passed_this_launch: true, default_input: null, input_devices: [] };
    const { rerender } = render(render3(unplugged));
    // 收音步驟變回未完成：首頁「前往設定」會落在這一步，不會跳過。
    expect(screen.getByRole("region", { name: "第 3 步：確認收音" })).toBeTruthy();
    expect(screen.getByText("沒有偵測到可用的麥克風，請接上或在系統設定選擇輸入裝置。")).toBeTruthy();
    expect(screen.queryByText("收音正常，可以繼續。")).toBeNull();
    expect((screen.getByRole("button", { name: "下一步：試說一句" }) as HTMLButtonElement).disabled).toBe(true);
    // 沒有裝置就不自動開始、也不能手動開始。
    expect((screen.getByRole("button", { name: "開始測試" }) as HTMLButtonElement).disabled).toBe(true);
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(micStarts()).toBe(0);
    // 指定的裝置拔掉、也沒有其他裝置：同樣不算通過。
    rerender(render3({ ...unplugged, input_device: "USB Mic" }));
    expect(screen.getByText("指定的 USB Mic 沒有連接，也沒有其他可用的麥克風。")).toBeTruthy();
    expect(screen.queryByText("收音正常，可以繼續。")).toBeNull();
    // 接回去後通過紀錄仍有效，這一步重新算完成。
    rerender(render3({ stt_ready: true, mic_test_passed_this_launch: true }));
    expect(screen.getByRole("button", { name: /3 確認收音/ }).textContent).toContain("已完成");
  });
  it("the practice step does not say ready when there is no microphone", () => {
    render(<Onboarding initialStep={3} status={{ ...base, stt_ready: true, setup_completed: true, mic_test_passed_this_launch: true, default_input: null, input_devices: [] }} mic={mic} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onDone={vi.fn()} />);
    expect(screen.getByRole("region", { name: "第 4 步：試說一句" })).toBeTruthy();
    expect(screen.queryByText("準備好了，等你完成第一次聽寫。")).toBeNull();
    expect(screen.getByText("請先完成前三項準備，再試說一句。")).toBeTruthy();
    expect(screen.getByRole("button", { name: /3 確認收音/ }).textContent).not.toContain("已完成");
  });
  it("offers the permission settings link only when blocked", () => {
    const { rerender } = render(render3({ microphone_permission: "authorized" }));
    expect(screen.queryByRole("button", { name: "打開麥克風權限設定" })).toBeNull();
    rerender(render3({ microphone_permission: "denied" }));
    expect(screen.getAllByRole("button", { name: "打開麥克風權限設定" })).toHaveLength(1);
  });
});

describe("optional AI polish step", () => {
  const services = (hasKey: boolean) => ({ active: "local", failover_ack: true, last_error: null, services: hasKey ? [{ id: "gemini", name: "Google Gemini", enabled: true, has_key: true, consented: true, models: [], health: null }] : [] });
  const commands = () => invoke.mock.calls.map(([command]) => command).filter((command) => command !== "get_stt_services" && command !== "set_practice_target");
  it("keeps finishing as the primary action and AI polish as a secondary one", async () => {
    invoke.mockImplementation(async (cmd) => cmd === "get_stt_services" ? services(true) : null);
    mount({ stt_ready: true, successful_pastes_this_launch: 0 });
    fireEvent.click(screen.getByRole("button", { name: /5 AI 整理（選用）/ }));
    const enable = await screen.findByRole("button", { name: "開啟 AI 整理" });
    expect(enable.className).toBe("btn");
    expect(screen.getByRole("button", { name: "完成首次設定" }).className).toBe("btn-primary");
    // 「選用」只寫在步驟條；換回原文的快捷鍵與結尾提醒都不在這一步。
    expect(screen.getByRole("heading", { name: "讓 AI 幫你整理文字" })).toBeTruthy();
    expect(screen.queryByText(/換回原文/)).toBeNull();
    expect(screen.queryByText(/不需要的話/)).toBeNull();
  });
  it("reuses the speech Gemini key: one click, no second paste", async () => {
    invoke.mockImplementation(async (cmd) => cmd === "get_stt_services" ? services(true) : null);
    mount({ stt_ready: true, setup_completed: true });
    fireEvent.click(screen.getByRole("button", { name: /5 AI 整理（選用）/ }));
    expect(await screen.findByText("會使用你在語音辨識加入的 Google 金鑰，不必再貼一次。")).toBeTruthy();
    expect(screen.queryByLabelText("Google AI Studio 金鑰")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "開啟 AI 整理" }));
    await waitFor(() => expect(commands()).toEqual(["set_llm_config", "set_local_only", "set_polish_mode"]));
    expect(invoke).toHaveBeenCalledWith("set_llm_config", expect.objectContaining({ provider: "custom", baseUrl: "https://generativelanguage.googleapis.com/v1beta/openai", confirmed: true }));
    expect(invoke).toHaveBeenCalledWith("set_local_only", { enabled: false, confirmed: true });
    expect(invoke).toHaveBeenCalledWith("set_polish_mode", { mode: "intent", confirmed: true });
  });
  it("without a Google key asks for one, saving it after switching to Gemini so it is shared", async () => {
    invoke.mockImplementation(async (cmd) => cmd === "get_stt_services" ? services(false) : null);
    mount({ stt_ready: true, setup_completed: true });
    fireEvent.click(screen.getByRole("button", { name: /5 AI 整理（選用）/ }));
    const button = await screen.findByRole("button", { name: "開啟 AI 整理" }) as HTMLButtonElement;
    await waitFor(() => expect(screen.getByLabelText("Google AI Studio 金鑰")).toBeTruthy());
    expect(button.disabled).toBe(true);
    fireEvent.change(screen.getByLabelText("Google AI Studio 金鑰"), { target: { value: " AIza-test " } });
    fireEvent.click(button);
    await waitFor(() => expect(commands()).toEqual(["set_llm_config", "set_llm_key", "set_local_only", "set_polish_mode"]));
    expect(invoke).toHaveBeenCalledWith("set_llm_key", { key: "AIza-test" });
  });
  it("shows the enabled state instead of asking again", async () => {
    mount({ stt_ready: true, setup_completed: true, effective_mode: "intent" });
    fireEvent.click(screen.getByRole("button", { name: /5 AI 整理（選用）/ }));
    expect(await screen.findByText("已開啟 AI 整理。")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "開啟 AI 整理" })).toBeNull();
  });
});
