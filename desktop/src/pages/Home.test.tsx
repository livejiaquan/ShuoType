import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Status } from "../types";
import type { UsageStats } from "../usageStats";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const handlers = vi.hoisted(() => new Map<string, (event: { payload: unknown }) => void>());
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); }) }));
import Home from "./Home";
const stats: UsageStats = { total_dictations: 601, total_characters: 57728, total_duration_s: 25980, timed_characters: 57728, active_days: 2, current_streak: 2, longest_streak: 2, skipped_records: 0, missing_duration: 0, first_day: "2026-02-01", daily: [{ date: "2026-02-01", count: 1 }, { date: "2026-10-01", count: 600 }], today: "2026-10-02" };
const status = { dictation_state: "idle", accessibility: true, hotkey_active: true, input_device: null, default_input: "MacBook Air Microphone", input_devices: ["MacBook Air Microphone"], stt_ready: true, setup_completed: true, history_enabled: true, hotkey: "Opt+Shift+C", model_label: "Large v3", context_enabled: true } as Status;
const props = { status, gotoSetup: vi.fn(), gotoSettings: vi.fn(), gotoSpeechSettings: vi.fn() };
afterEach(cleanup);
beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation(async (command) => {
    if (command === "get_usage_stats") return stats;
    if (command === "get_stt_services") return { active: "local", services: [], failover_ack: true };
    if (command === "get_llm_config") return { provider: "off", polish_mode: "raw", effective_mode: "raw" };
    return null;
  });
});
it("shows four insights, compact totals, formula and data routes without requesting recent transcripts", async () => {
  render(<Home {...props} />);
  expect(await screen.findByText("57.7K")).toBeTruthy();
  const metrics = screen.getByLabelText("累積使用統計");
  expect(metrics.querySelectorAll(":scope > div")).toHaveLength(4);
  expect(within(metrics).getByText("7")).toBeTruthy();
  expect(within(metrics).getByText("13")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:"節省時間怎麼算與打字速度"}));
  expect((screen.getByLabelText("打字速度（字／分）") as HTMLInputElement).value).toBe("40");
  // 用一句話說明怎麼估算，不顯示 max(…) 這種公式。
  expect(screen.queryByText(/max\(/)).toBeNull();
  expect(screen.getByText(/減去實際說話的時間/)).toBeTruthy();
  expect(await screen.findByText("只在這台 Mac 使用")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "隱私設定" }));
  expect(props.gotoSettings).toHaveBeenCalled();
  expect(invoke.mock.calls.some(([command]) => command === "get_history")).toBe(false);
  expect(screen.queryByText("繼續設定")).toBeNull();
  expect(screen.getByRole("button", { name: "統計範圍與計算方式" })).toBeTruthy();
});
it("does not represent a read error as zero usage and permits retry", async () => {
  let failed = true;
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => {
    if (command === "get_usage_stats" && failed) throw new Error("unavailable");
    return original(command, args);
  });
  render(<Home {...props} />);
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.queryByLabelText("累積使用統計")).toBeNull();
  failed = false;
  fireEvent.click(screen.getByRole("button", { name: "重試" }));
  expect(await screen.findByText("57.7K")).toBeTruthy();
});
it("keeps the post-edit rate card off the home page even with enough samples", async () => {
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => command === "get_usage_stats" ? { ...stats, post_edit_rates: [
    { mode: "natural", samples: 5, inserted_chars: 100, changed_chars: 12 },
    { mode: "raw", samples: 4, inserted_chars: 40, changed_chars: 0 },
  ] } : original(command, args));
  render(<Home {...props} />);
  await screen.findByLabelText("快捷鍵");
  expect(screen.queryByText("12.0%")).toBeNull();
  expect(screen.queryByLabelText("貼上後修改率")).toBeNull();
});
it("explains an unreadable config instead of sending a configured user back to setup", async () => {
  render(<Home {...props} status={{ ...status, setup_completed: false, config_error: true, history_enabled: false, context_enabled: false }} />);
  await screen.findByLabelText("累積使用統計");
  expect(screen.getByRole("alert").textContent).toContain("讀不到設定檔");
  expect(screen.getByRole("alert").textContent).toContain("~/.shuotype/config.json");
  expect(screen.queryByRole("button", { name: "繼續設定" })).toBeNull();
});
it("keeps the setup entry on an empty home and hides the edit card without sufficient samples", async () => {
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => command === "get_usage_stats" ? { ...stats, total_characters: 0, total_duration_s: 0, timed_characters: 0, active_days: 0, current_streak: 0, longest_streak: 0, first_day: null, daily: [], post_edit_rates: [{ mode: "raw", samples: 4, inserted_chars: 40, changed_chars: 0 }] } : original(command, args));
  render(<Home {...props} status={{ ...status, setup_completed: false, translate_hotkey: "", rewrite_hotkey: "" }} />);
  await screen.findByLabelText("累積使用統計");
  fireEvent.click(screen.getByRole("button", { name: "繼續設定" }));
  expect(props.gotoSetup).toHaveBeenCalled();
  expect(screen.queryByLabelText("貼上後修改率")).toBeNull();
  expect(screen.queryByText("翻譯")).toBeNull();
  expect(screen.queryByText("改寫")).toBeNull();
});
it("uses configured typing speed and omits runtime-disabled shortcuts", async () => {
  render(<Home {...props} status={{ ...status, typing_speed_cpm: 80, hotkey_disabled_actions: [{ action: "translate_hotkey", message: "翻譯：無法註冊" }, { action: "rewrite_hotkey", message: "改寫選取文字：快捷鍵衝突" }] }} />);
  await screen.findByLabelText("累積使用統計");
  fireEvent.click(screen.getByRole("button", {name:"節省時間怎麼算與打字速度"}));
  expect((screen.getByLabelText("打字速度（字／分）") as HTMLInputElement).value).toBe("80");
  expect(screen.queryByText("翻譯")).toBeNull();
  expect(screen.queryByText("改寫")).toBeNull();
});
it("names the translation target in the shortcut hint", async () => {
  render(<Home {...props} status={{ ...status, target_language: "ja" }} />);
  expect(await screen.findByText("說中文，貼上日文")).toBeTruthy();
});
it("lists the two rescue shortcuts as symbols, using defaults when unset", async () => {
  render(<Home {...props} status={{ ...status, paste_last_hotkey: "Ctrl+Shift+V" }} />);
  const card = await screen.findByLabelText("快捷鍵");
  // 跟上面的快捷鍵一樣用鍵帽，⌃ 是鍵帽上的 Control 符號，不是純文字的 ^。
  const extras = card.querySelector(".shortcut-extras") as HTMLElement;
  expect(within(extras).getByText("貼上上一筆")).toBeTruthy();
  expect(within(extras).getByLabelText("Control + Shift + V")).toBeTruthy();
  expect(within(extras).getByText("換回原文")).toBeTruthy();
  expect(within(extras).getByLabelText("Control + Command + Z")).toBeTruthy();
  expect([...extras.querySelectorAll("kbd")].map((key) => key.textContent)).toEqual(["⌃", "⇧", "V", "⌃", "⌘", "Z"]);
  expect(extras.textContent).not.toContain("^");
});
it("leaves out rescue shortcuts that are disabled or cleared", async () => {
  render(<Home {...props} status={{ ...status, paste_last_hotkey: "", hotkey_disabled_actions: [{ action: "revert_raw_hotkey", message: "換回原文：快捷鍵衝突" }] }} />);
  const card = await screen.findByLabelText("快捷鍵");
  expect(within(card).queryByText(/貼上上一筆/)).toBeNull();
  expect(within(card).queryByText(/換回原文/)).toBeNull();
  expect(card.querySelector(".shortcut-extras")).toBeNull();
});
it("pages the calendar backward and returns to the current period", async () => {
  render(<Home {...props} />);
  const next = await screen.findByRole("button", { name: "較新的 26 週" }) as HTMLButtonElement;
  expect(next.disabled).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "較早的 26 週" }));
  expect(next.disabled).toBe(false);
  expect(screen.queryByLabelText("2026年10月2日，0 次聽寫")).toBeNull();
  fireEvent.click(next);
  expect(screen.getByLabelText("2026年10月2日，0 次聽寫")).toBeTruthy();
});
it("writes calendar dates one way and previews a hovered day in the readout instead of a tooltip", async () => {
  render(<Home {...props} />);
  const day = await screen.findByLabelText("2026年10月1日，600 次聽寫");
  expect(day.getAttribute("title")).toBeNull();
  expect(screen.getByText("2026年4月 – 2026年10月")).toBeTruthy();
  const readout = document.querySelector(".activity-footer p") as HTMLElement;
  expect(readout.textContent).toBe("2026年10月2日0 次聽寫");
  fireEvent.mouseEnter(day);
  expect(readout.textContent).toBe("2026年10月1日600 次聽寫");
  fireEvent.mouseLeave(day.closest(".activity-grid") as HTMLElement);
  expect(readout.textContent).toBe("2026年10月2日0 次聽寫");
});

const cloud = (id: string, name: string, enabled = true) => ({ id, name, enabled });
const withStt = (view: unknown) => {
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => command === "get_stt_services" ? view : original(command, args));
};
it("failover_banner_shows_once_and_acks", async () => {
  withStt({ services: [cloud("gemini", "Google Gemini"), cloud("elevenlabs", "ElevenLabs")], active: "gemini", last_error: null, failover_ack: false });
  const gotoSpeechSettings = vi.fn();
  render(<Home {...props} gotoSpeechSettings={gotoSpeechSettings} />);
  const banner = (await screen.findByText(/自動改用下一個服務/)).closest(".setup-prompt") as HTMLElement;
  expect(banner.textContent).toBe("辨識失敗時會自動改用下一個服務。排在後面的 ElevenLabs 會在前一家失敗時收到你的音訊。查看順序知道了");
  fireEvent.click(within(banner).getByRole("button", { name: "查看順序" }));
  expect(gotoSpeechSettings).toHaveBeenCalled();
  expect(invoke.mock.calls.some(([command]) => command === "ack_stt_failover")).toBe(false);
  fireEvent.click(within(banner).getByRole("button", { name: "知道了" }));
  await waitFor(() => expect(screen.queryByText(/自動改用下一個服務/)).toBeNull());
  expect(invoke).toHaveBeenCalledWith("ack_stt_failover");
});
it("no_banner_when_acknowledged_or_single_service", async () => {
  withStt({ services: [cloud("gemini", "Google Gemini"), cloud("elevenlabs", "ElevenLabs")], active: "gemini", last_error: null, failover_ack: true });
  render(<Home {...props} />);
  await screen.findByLabelText("累積使用統計");
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_stt_services"));
  expect(screen.queryByText(/自動改用下一個服務/)).toBeNull();
  cleanup();
  // 只有一家已啟用（另一家停用）也不顯示。
  withStt({ services: [cloud("gemini", "Google Gemini"), cloud("elevenlabs", "ElevenLabs", false)], active: "gemini", last_error: null, failover_ack: false });
  render(<Home {...props} />);
  await screen.findByLabelText("累積使用統計");
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_stt_services"));
  expect(screen.queryByText(/自動改用下一個服務/)).toBeNull();
});

it("disables retry and shows feedback until a delayed request completes", async () => {
  let finish: (value: UsageStats) => void = () => {};
  let calls = 0;
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => {
    if (command !== "get_usage_stats") return original(command, args);
    if (++calls === 1) return Promise.reject(new Error("unavailable"));
    return new Promise<UsageStats>((resolve) => { finish = resolve; });
  });
  render(<Home {...props} />);
  fireEvent.click(await screen.findByRole("button", { name: "重試" }));
  const retry = screen.getByRole("button", { name: "重試中…" }) as HTMLButtonElement;
  expect(retry.disabled).toBe(true);
  expect(retry.getAttribute("aria-busy")).toBe("true");
  expect(screen.getByText("正在讀取使用紀錄…")).toBeTruthy();
  fireEvent.click(retry);
  expect(calls).toBe(2);
  finish(stats);
  expect(await screen.findByText("57.7K")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "重試中…" })).toBeNull();
});
it("f04 history mutation refreshes statistics and rejects a late previous result", async () => {
  let finish!: (value: UsageStats) => void;
  let changed = false;
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => {
    if (command === "get_usage_stats") return changed ? Promise.resolve({ ...stats, total_characters: 0, total_dictations: 0 }) : new Promise((resolve) => { finish = resolve; });
    return original(command, args);
  });
  render(<Home {...props} />);
  await waitFor(() => expect(finish).toBeTypeOf("function"));
  changed = true;
  act(() => { window.dispatchEvent(new Event("shuotype-history-changed")); });
  await waitFor(() => expect(screen.getByLabelText("累積使用統計")).toBeTruthy());
  await act(async () => { finish(stats); });
  expect(screen.queryByText("57.7K")).toBeNull();
});

it("offers the failover acknowledgement only in the home banner, not again in the settings list", async () => {
  const { default: SttServices } = await import("../components/SttServices");
  let ack = false;
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "ack_stt_failover") { ack = true; return null; }
    if (cmd === "get_stt_services") return { services: [cloud("gemini", "Google Gemini"), cloud("elevenlabs", "ElevenLabs")].map((s) => ({ ...s, models: [], has_key: true, consented: true })), active: "gemini", last_error: null, failover_ack: ack };
    return original(cmd, args);
  });
  render(<><Home {...props} /><SttServices localSub="Whisper" localReady /></>);
  await screen.findByText(/自動改用下一個服務/);
  await screen.findByText("由上往下依序使用，失敗時改用下一個。");
  expect(screen.getAllByRole("button", { name: "知道了" })).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "知道了" }));
  await waitFor(() => expect(screen.queryByText(/自動改用下一個服務/)).toBeNull());
  expect(ack).toBe(true);
});

it("says unfinished setup only in the rail card, then shows one banner at a time: failover, then update", async () => {
  withStt({ services: [cloud("gemini", "Google Gemini"), cloud("elevenlabs", "ElevenLabs")], active: "gemini", last_error: null, failover_ack: false });
  mockUpdate(update({}));
  const prompts = () => [...document.querySelectorAll(".setup-prompt")].map((node) => node.textContent);
  const { rerender } = render(<Home {...props} status={{ ...status, setup_completed: false }} />);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("check_for_update", { force: false }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_stt_services"));
  await act(async () => {});
  // 還不能聽寫時：上方不重複講首次設定，也先不講換手；只剩跟聽寫無關的新版通知。
  expect(within(screen.getByLabelText("快捷鍵")).getByText("還沒完成首次設定。")).toBeTruthy();
  expect(screen.queryByText(/完成首次設定，開始聽寫/)).toBeNull();
  expect(screen.queryByText(/自動改用下一個服務/)).toBeNull();
  expect(prompts()).toHaveLength(1);
  expect(prompts()[0]).toContain("已推出");
  rerender(<Home {...props} />);
  await screen.findByText(/自動改用下一個服務/);
  expect(prompts()).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: "知道了" }));
  await screen.findByText(/已推出/);
  expect(prompts()).toHaveLength(1);
  expect(screen.queryByText(/自動改用下一個服務/)).toBeNull();
});
const update = (patch: Record<string, unknown>) => ({ current: "0.1.0", latest: "0.2.0", newer: true, skipped: false, enabled: true, error: null, ...patch });
function mockUpdate(view: unknown) {
  const base = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => command === "check_for_update" ? view : base(command, args));
}
it("shows a new-version banner that opens only the release page or skips this version", async () => {
  mockUpdate(update({}));
  render(<Home {...props} />);
  expect(await screen.findByText(/已推出/)).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("check_for_update", { force: false });
  fireEvent.click(screen.getByRole("button", { name: "下載" }));
  expect(invoke).toHaveBeenCalledWith("open_release_page");
  fireEvent.click(screen.getByRole("button", { name: "略過這版" }));
  await waitFor(() => expect(screen.queryByText(/已推出/)).toBeNull());
  expect(invoke).toHaveBeenCalledWith("skip_update_version", { version: "0.2.0" });
});
it.each([[{ skipped: true }], [{ newer: false, latest: "0.1.0" }], [{ newer: false, latest: null }]])("stays quiet when there is nothing to show: %o", async (patch) => {
  mockUpdate(update(patch));
  render(<Home {...props} />);
  await screen.findByText("57.7K");
  expect(screen.queryByText(/已推出/)).toBeNull();
});
it("shows no status when everything is ready, only the shortcuts", async () => {
  render(<Home {...props} />);
  const card = await screen.findByLabelText("快捷鍵");
  expect(within(card).getByRole("heading", { name: "快捷鍵" })).toBeTruthy();
  expect(within(card).queryByText(/可以開始聽寫|還不能聽寫|待命中/)).toBeNull();
  expect(within(card).queryByRole("button")).toBeNull();
  expect(card.querySelector(".dot")).toBeNull();
});
it("says what is blocking dictation and links to setup", async () => {
  const gotoSetup = vi.fn();
  render(<Home {...props} gotoSetup={gotoSetup} status={{ ...status, accessibility: false, hotkey_active: false }} />);
  const card = await screen.findByLabelText("快捷鍵");
  expect(within(card).getByText("還不能聽寫")).toBeTruthy();
  expect(within(card).getByText("需要輔助使用權限，快捷鍵才會生效。")).toBeTruthy();
  fireEvent.click(within(card).getByRole("button", { name: "前往設定" }));
  expect(gotoSetup).toHaveBeenCalled();
});
it("an unreadable config is explained once at the top, not as unfinished setup in the rail", async () => {
  render(<Home {...props} status={{ ...status, setup_completed: false, config_error: true }} />);
  const card = await screen.findByLabelText("快捷鍵");
  expect(screen.getByRole("alert").textContent).toBe("讀不到設定檔，ShuoType 先用預設值執行，變更不會儲存。修好或移走 ~/.shuotype/config.json 後重新打開 ShuoType。");
  expect(within(card).queryByText("還不能聽寫")).toBeNull();
  expect(screen.queryByText("還沒完成首次設定。")).toBeNull();
});
it("names the section 活動 and keeps one estimate hint on saved time", async () => {
  render(<Home {...props} />);
  await screen.findByText("57.7K");
  expect(screen.getByRole("heading", { name: "活動" })).toBeTruthy();
  expect(screen.queryByRole("heading", { name: "洞察" })).toBeNull();
  expect(screen.queryByText("估算")).toBeNull();
  expect(screen.getByRole("button", { name: "節省時間怎麼算與打字速度" })).toBeTruthy();
});
it("explains the statistics in two sentences with the unified date format", async () => {
  render(<Home {...props} />);
  fireEvent.click(await screen.findByRole("button", { name: "統計範圍與計算方式" }));
  const popover = screen.getByRole("dialog", { name: "統計範圍與計算方式" });
  expect([...popover.children].map((node) => node.textContent)).toEqual([
    "統計自2026年2月1日起本機保存的聽寫，清除歷史會一併清除。",
    "字數含標點、不含空白，沒有文字的錄音不計入。",
  ]);
});
it("replaces an all-zero dashboard with one line when there is no dictation yet", async () => {
  const empty = { ...stats, total_dictations: 0, total_characters: 0, total_duration_s: 0, timed_characters: 0, active_days: 0, current_streak: 0, longest_streak: 0, first_day: null, daily: [] };
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (command, args) => command === "get_usage_stats" ? empty : original(command, args));
  render(<Home {...props} />);
  expect(await screen.findByText("還沒有聽寫紀錄。說完第一句，這裡就會開始累積。")).toBeTruthy();
  expect(screen.queryByLabelText("累積使用統計")).toBeNull();
  expect(screen.queryByRole("group", { name: /每日聽寫次數/ })).toBeNull();
  expect(screen.queryByRole("button", { name: "統計範圍與計算方式" })).toBeNull();
  cleanup();
  // 歷史保存關閉時不說「會開始累積」，只留關閉的說明。
  render(<Home {...props} status={{ ...status, history_enabled: false }} />);
  expect(await screen.findByText(/歷史保存已關閉/)).toBeTruthy();
  await act(async () => {});
  expect(screen.queryByText(/還沒有聽寫紀錄/)).toBeNull();
});
it("does not ask for accessibility again when it is granted but the hotkey is off", async () => {
  render(<Home {...props} status={{ ...status, accessibility: true, hotkey_active: false }} />);
  const card = await screen.findByLabelText("快捷鍵");
  expect(within(card).getByText("已授權，快捷鍵未開啟。")).toBeTruthy();
  expect(within(card).queryByText(/需要輔助使用權限/)).toBeNull();
});
it("is not ready when there is no usable microphone", async () => {
  const noMic = { ...status, input_device: "Wireless Mic Rx", default_input: null, input_devices: [] } as Status;
  render(<Home {...props} status={noMic} />);
  const card = await screen.findByLabelText("快捷鍵");
  expect(within(card).getByText("還不能聽寫")).toBeTruthy();
  expect(within(card).getByText("沒有可用的麥克風。")).toBeTruthy();
  expect(within(card).queryByRole("button", { name: "試說一句" })).toBeNull();
});
it("reloads usage stats only when a dictation finishes, not on every state change", async () => {
  const { rerender } = render(<Home {...props} />);
  await screen.findByText("57.7K");
  const reads = () => invoke.mock.calls.filter(([command]) => command === "get_usage_stats").length;
  const before = reads();
  rerender(<Home {...props} status={{ ...status, dictation_state: "recording" }} />);
  rerender(<Home {...props} status={{ ...status, dictation_state: "processing" }} />);
  rerender(<Home {...props} status={{ ...status, dictation_state: "idle" }} />);
  await act(async () => {});
  expect(reads()).toBe(before);
  await waitFor(() => expect(handlers.has("dictation-status")).toBe(true));
  await act(async () => { handlers.get("dictation-status")?.({ payload: { session: 1, phase: "processing", outcome: null, recovery_available: false } }); });
  expect(reads()).toBe(before);
  await act(async () => { handlers.get("dictation-status")?.({ payload: { session: 1, phase: "finished", outcome: "pasted", recovery_available: false } }); });
  expect(reads()).toBe(before + 1);
});
