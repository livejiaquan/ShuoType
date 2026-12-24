import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import SttServices, { type SttModel, type SttService, type SttServicesView } from "./SttServices";
import { TEST_GUIDE_VIEW } from "./ProviderGuide.fixture";
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

const model = (id: string, label: string, recommended: boolean, median_ms: number | null = null): SttModel => ({
  id, label, description: "說明", recommended, median_ms, samples: median_ms === null ? 0 : 3,
  free_quota: id.startsWith("gemini") ? { level: recommended ? "較多" : "很少，約每天 20 次", source: "測試", warn: !recommended } : null,
});
const GEMINI_MODELS = [model("gemini-3.5-flash-lite", "Gemini 3.5 Flash-Lite", true, 2600), model("gemini-3.8-flash", "Gemini 3.8 Flash", false)];
const NEW_SVC: Record<string, { name: string; host: string; models: SttModel[] }> = {
  groq: { name: "Groq", host: "api.groq.com", models: [model("whisper-large-v3", "Whisper large-v3", true), model("whisper-large-v3-turbo", "Whisper large-v3 Turbo", false)] },
  deepgram: { name: "Deepgram", host: "api.deepgram.com", models: [model("nova-3", "Nova-3", true)] },
  openai: { name: "OpenAI", host: "api.openai.com", models: [model("gpt-transcribe", "GPT Transcribe", true), model("gpt-4o-mini-transcribe", "GPT-4o mini Transcribe", false)] },
  mistral: { name: "Mistral", host: "api.mistral.ai", models: [model("voxtral-mini-latest", "Voxtral Mini", true)] },
};
const newSvc = (id: string, over: Partial<SttService> = {}): SttService => svc({
  id, name: NEW_SVC[id].name, host: NEW_SVC[id].host, models: NEW_SVC[id].models, model_label: NEW_SVC[id].models[0].label,
  selected_model: NEW_SVC[id].models[0].id, use_keyterms: false, has_key: true, consented: true, enabled: true, ...over,
});
const svc = (over: Partial<SttService> & { id: string }): SttService => ({
  name: over.id === "gemini" ? "Google Gemini" : "ElevenLabs",
  model_label: over.id === "gemini" ? "Gemini 3.5 Flash-Lite" : "Scribe v2",
  host: over.id === "gemini" ? "generativelanguage.googleapis.com" : "api.elevenlabs.io",
  enabled: false, has_key: false, consented: false,
  shares_polish_key: over.id === "gemini" || over.id === "openai",
  no_verbatim: over.id === "elevenlabs" ? true : null,
  use_keyterms: over.id === "elevenlabs" ? false : null,
  models: over.id === "gemini" ? GEMINI_MODELS : [model("scribe_v2", "Scribe v2", true)],
  selected_model: over.id === "gemini" ? "gemini-3.5-flash-lite" : "scribe_v2",
  health: null, health_until: null, health_retry: false, health_reason: null,
  ...over,
});
let view: SttServicesView;
beforeEach(() => {
  view = { services: [], active: "local", last_error: null, failover_ack: true, ...TEST_GUIDE_VIEW };
  invoke.mockReset();
  invoke.mockImplementation(async (cmd: string, args: { services?: { id: string; enabled: boolean }[] }) => {
    if (cmd === "update_stt_services") {
      view = { ...view, services: (args.services ?? []).map((e) => ({ ...(view.services.find((s) => s.id === e.id) ?? svc({ id: e.id })), enabled: e.enabled })) };
    }
    return view;
  });
});
const renderIt = () => render(<SttServices localSub="Large v3 · 在這台 Mac 上處理" localReady />);
/** 面板裡某一家的那一列。 */
const guideRow = (name: string) => within(screen.getByRole("dialog")).getByRole("button", { name: new RegExp(`^${name}`) }).closest(".pg-row") as HTMLElement;
const addIn = (name: string) => within(guideRow(name)).getByRole("button", { name: "加入" });
const cancelDialog = () => {
  const event = new Event("cancel", { cancelable: true });
  fireEvent(screen.getByRole("dialog"), event);
  return event;
};

it("starts local-only and adds Gemini from the panel, opening its settings", async () => {
  renderIt();
  fireEvent.click(await screen.findByRole("button", { name: /加入雲端服務/ }));
  const dialog = screen.getByRole("dialog", { name: "加入雲端服務" });
  // 六家依有沒有免費額度分兩組，組名取代逐列標籤；每列只有名稱、一行額度與一顆「加入」。
  for (const name of ["Google Gemini", "Groq", "Deepgram", "ElevenLabs", "OpenAI", "Mistral"]) expect(guideRow(name)).toBeTruthy();
  const freeGroup = within(dialog).getByRole("region", { name: "有免費額度" });
  const paidGroup = within(dialog).getByRole("region", { name: "付費" });
  expect(within(freeGroup).getByRole("button", { name: /^Groq/ })).toBeTruthy();
  expect(within(paidGroup).getByRole("button", { name: /^OpenAI/ })).toBeTruthy();
  expect(within(freeGroup).queryByRole("button", { name: /^OpenAI/ })).toBeNull();
  expect(within(dialog).queryByText("依用量付費")).toBeNull();
  expect(within(guideRow("Groq")).getAllByRole("button")).toHaveLength(2);
  expect(within(guideRow("Groq")).getAllByRole("button", { name: "加入" })).toHaveLength(1);
  // 取得金鑰與共用金鑰說明收在細節裡，收合時不出現。
  expect(within(dialog).queryByRole("button", { name: "取得金鑰 ↗" })).toBeNull();
  expect(within(dialog).queryByText("同一把金鑰也能用在 AI 整理、翻譯、改寫")).toBeNull();
  expect(within(dialog).queryByText("語音辨識")).toBeNull();
  fireEvent.click(addIn("Google Gemini"));
  expect(screen.getByText("免費方案的內容可能用於改進 Google 產品。")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "加入" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("update_stt_services", { services: [{ id: "gemini", enabled: false }] }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_stt_service_consent", { id: "gemini", consented: true }));
  expect(await screen.findByLabelText("Google Gemini 金鑰")).toBeTruthy();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByRole("button", { name: "到 Google AI Studio 取得 ↗" })).toBeTruthy();
  expect(screen.getByText("generativelanguage.googleapis.com")).toBeTruthy();
});

it("a row expands to its details and opens key pages and sources only by id and index", async () => {
  renderIt();
  fireEvent.click(await screen.findByRole("button", { name: /加入雲端服務/ }));
  const toggle = within(guideRow("Google Gemini")).getByRole("button", { name: /^Google Gemini/ });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByText("免費層不收費")).toBeNull();
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByText("免費層不收費")).toBeTruthy();
  // 資料可能拿去訓練的那一行用提醒色。
  expect(screen.getByText("免費層的內容可能拿來改進 Google 產品").className).toBe("warn");
  // 官方沒寫明的句子不顯示：整句都是就整列拿掉，其餘句子照常顯示。
  expect(within(guideRow("Google Gemini")).queryByText("信用卡")).toBeNull();
  expect(within(guideRow("Google Gemini")).getByText("ShuoType 實測可用")).toBeTruthy();
  expect(within(guideRow("Google Gemini")).queryByText(/沒寫明/)).toBeNull();
  // 只有 Gemini 說明同一把金鑰還能用在哪裡。
  expect(within(guideRow("Google Gemini")).getByText("同一把金鑰也能用在 AI 整理、翻譯、改寫")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "使用條款 ↗" }));
  expect(invoke).toHaveBeenCalledWith("open_stt_guide_source", { id: "gemini", index: 1 });
  fireEvent.click(within(guideRow("Groq")).getByRole("button", { name: /^Groq/ }));
  expect(screen.queryByText("同一把金鑰也能用在 AI 整理、翻譯、改寫")).toBeNull();
  fireEvent.click(within(guideRow("Groq")).getByRole("button", { name: "取得金鑰 ↗" }));
  expect(invoke).toHaveBeenCalledWith("open_stt_key_page", { id: "groq" });
  expect(writeCalls()).toHaveLength(0);
  expect(screen.getByText("2026-12-03 查證，以各家官網為準")).toBeTruthy();
});

it("says the data may be out of date once it is older than 90 days", async () => {
  view = { ...view, guide_verified_on: "2020-01-01" };
  renderIt();
  fireEvent.click(await screen.findByRole("button", { name: /加入雲端服務/ }));
  expect(screen.getByText("2020-01-01 查證，可能已過期，以各家官網為準")).toBeTruthy();
});

it("disables the switch of a service that lacks key or consent and says so once, in the subtitle", async () => {
  view = { ...view, services: [svc({ id: "gemini" })] };
  renderIt();
  const toggle = await screen.findByLabelText("開啟 Google Gemini") as HTMLInputElement;
  expect(toggle.disabled).toBe(true);
  fireEvent.click(toggle);
  expect(invoke).not.toHaveBeenCalledWith("update_stt_services", expect.anything());
  // 狀態只在副標寫一次，用提醒色；展開區底部不再重複。
  const state = screen.getByText("需要金鑰");
  expect(state.closest(".svc-sub")).toBeTruthy();
  expect(state.classList.contains("warn")).toBe(true);
  expect(screen.getAllByText(/需要金鑰/)).toHaveLength(1);
  // 點標題列就展開與收合，沒有另一顆「完成」。
  fireEvent.click(document.querySelector(".svc-item")!);
  expect(screen.getByRole("button", { name: "收合 Google Gemini 設定" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "完成" })).toBeNull();
  fireEvent.click(document.querySelector(".svc-item")!);
  expect(screen.getByRole("button", { name: "展開 Google Gemini 設定" })).toBeTruthy();
});

it("keeps a switch that is on usable even without a key, so it can be turned off", async () => {
  view = { ...view, services: [svc({ id: "gemini", enabled: true })] };
  renderIt();
  const toggle = await screen.findByLabelText("開啟 Google Gemini") as HTMLInputElement;
  expect(toggle.checked).toBe(true);
  expect(toggle.disabled).toBe(false);
});

it("calls a missing cloud consent 同意, keeping 授權 for macOS permissions", async () => {
  view = { ...view, services: [svc({ id: "gemini", has_key: true })] };
  renderIt();
  expect(await screen.findByText("需要同意")).toBeTruthy();
  expect(screen.queryByText(/授權/)).toBeNull();
});

it("saves the key and consent through dedicated commands", async () => {
  view = { ...view, services: [svc({ id: "gemini" })] };
  renderIt();
  fireEvent.change(await screen.findByLabelText("Google Gemini 金鑰"), { target: { value: "test-key-not-real" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_stt_service_key", { id: "gemini", key: "test-key-not-real" }));
  fireEvent.click(screen.getByLabelText("允許傳送音訊至 Google Gemini"));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_stt_service_consent", { id: "gemini", consented: true }));
});

it("removes a saved key only after confirmation, warning that AI polish shares the Gemini key", async () => {
  view = { ...view, services: [svc({ id: "gemini", has_key: true, consented: true, enabled: true })], active: "gemini" };
  renderIt();
  fireEvent.click(await screen.findByRole("button", { name: "移除金鑰" }));
  const dialog = screen.getByRole("alertdialog", { name: "確認移除 Google Gemini 金鑰" });
  expect(dialog.textContent).toContain("關閉這個服務");
  expect(dialog.textContent).toContain("AI 整理若使用 Google Gemini");
  expect(invoke).not.toHaveBeenCalledWith("set_stt_service_key", expect.anything());
  fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
  expect(screen.queryByRole("alertdialog")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "移除金鑰" }));
  fireEvent.click(within(screen.getByRole("alertdialog", { name: "確認移除 Google Gemini 金鑰" })).getByRole("button", { name: "移除" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_stt_service_key", { id: "gemini", key: "" }));
  await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
});

it("does not mention AI polish when removing a key only speech recognition uses", async () => {
  view = { ...view, services: [svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true })], active: "elevenlabs" };
  renderIt();
  fireEvent.click(await screen.findByRole("button", { name: "移除金鑰" }));
  expect(screen.getByRole("alertdialog", { name: "確認移除 ElevenLabs 金鑰" }).textContent).not.toContain("AI 整理");
});

it("reorders with the keyboard and removes a service", async () => {
  view = { ...view, services: [svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true }), svc({ id: "gemini" })], active: "elevenlabs" };
  renderIt();
  fireEvent.keyDown(await screen.findByRole("button", { name: /Google Gemini：拖曳/ }), { key: "ArrowUp" });
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("update_stt_services", { services: [{ id: "gemini", enabled: false }, { id: "elevenlabs", enabled: true }] }));
  await waitFor(() => expect((screen.getAllByRole("button", { name: "移除服務" })[0] as HTMLButtonElement).disabled).toBe(false));
  const removeButtons = screen.getAllByRole("button", { name: "移除服務" });
  fireEvent.click(removeButtons[0]);
  await waitFor(() => expect(invoke).toHaveBeenLastCalledWith("update_stt_services", { services: [{ id: "elevenlabs", enabled: true }] }));
});

it("shows ElevenLabs-only options only on ElevenLabs and has no separate status column", async () => {
  view = { ...view, services: [svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true }), svc({ id: "gemini", has_key: true, consented: true })], active: "elevenlabs" };
  renderIt();
  await screen.findByRole("switch", { name: "開啟 ElevenLabs" });
  // 開關已經表示開或關：不寫「使用中」「已開啟／已關閉」，也沒有獨立的狀態欄。
  expect(screen.queryByText("使用中")).toBeNull();
  expect(screen.queryByText(/^已(開啟|關閉)$/)).toBeNull();
  expect(document.querySelector(".svc-status")).toBeNull();
  expect(screen.getAllByRole("switch", { name: "去除口語贅詞" })).toHaveLength(1);
  expect(screen.getAllByRole("switch", { name: "使用字典詞彙" })).toHaveLength(1);
  fireEvent.click(screen.getByRole("switch", { name: "去除口語贅詞" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_stt_service_option", { id: "elevenlabs", option: "no_verbatim", value: false }));
});

it("shows the model row only when a service has more than one model, and switches models", async () => {
  view = { ...view, services: [svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true }), svc({ id: "gemini", has_key: true, consented: true })], active: "elevenlabs" };
  renderIt();
  await screen.findByRole("switch", { name: "開啟 ElevenLabs" });
  // ElevenLabs 只有一個模型：沒有模型選項；Gemini 有兩個：一個下拉選單。
  expect(screen.queryByRole("combobox", { name: "ElevenLabs 模型" })).toBeNull();
  const select = screen.getByRole("combobox", { name: "Google Gemini 模型" }) as HTMLSelectElement;
  expect([...select.options].map((o) => o.textContent)).toEqual(["Gemini 3.5 Flash-Lite（推薦）", "Gemini 3.8 Flash"]);
  expect(select.value).toBe("gemini-3.5-flash-lite");
  fireEvent.change(select, { target: { value: "gemini-3.8-flash" } });
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_stt_service_model", { id: "gemini", model: "gemini-3.8-flash" }));
});

it("keeps level-3 details collapsed until asked", async () => {
  view = { ...view, services: [svc({ id: "gemini", has_key: true, consented: true, enabled: true })], active: "gemini" };
  renderIt();
  const dataToggle = await screen.findByRole("button", { name: /資料如何處理/ });
  expect(dataToggle.getAttribute("aria-expanded")).toBe("false");
  expect(screen.getByText("generativelanguage.googleapis.com").closest(".svc-l3")?.classList.contains("open")).toBe(false);
  fireEvent.click(dataToggle);
  expect(dataToggle.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByText("generativelanguage.googleapis.com").closest(".svc-l3")?.classList.contains("open")).toBe(true);
  // 金鑰已存好時，金鑰列顯示計費說明而不是取得連結。
  expect(screen.getByText("免費方案 · 未在 Google 綁定付款就不會收費")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /到 Google AI Studio 取得/ })).toBeNull();
  // Gemini 沒有專屬開關：沒有「進階選項」。
  expect(screen.queryByRole("button", { name: /進階選項/ })).toBeNull();
});

/** 今天的本地時間（今天內只顯示時:分）。 */
const todayAt = (h: number, m: number) => {
  const d = new Date();
  d.setHours(h, m, 0, 0);
  return d.toISOString();
};

it("quota_recovery_on_another_day_shows_the_date", async () => {
  const d = new Date();
  d.setDate(d.getDate() + 3);
  d.setHours(8, 5, 0, 0);
  view = { ...view, active: "local", services: [
    svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true, health: "quota_exhausted", health_until: d.toISOString(), health_retry: false }),
  ] };
  renderIt();
  expect(await screen.findByText(`額度用完 · 約 ${d.getMonth() + 1}月${d.getDate()}日 08:05 恢復`)).toBeTruthy();
});

it("shows_quota_exhausted_with_local_time", async () => {
  // 以本地時間 15:07 建立，轉成後端送來的 UTC 字串，畫面應換回本地時間。
  const until = todayAt(15, 7);
  view = { ...view, active: "elevenlabs", services: [
    svc({ id: "gemini", has_key: true, consented: true, enabled: true, health: "quota_exhausted", health_until: until }),
    svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true, health: "busy" }),
  ] };
  renderIt();
  // 額度用完、暫時忙碌都會自己恢復，不用使用者處理：寫在副標，不用提醒色。
  const quota = await screen.findByText("額度用完 · 約 15:07 恢復");
  expect(quota.closest(".svc-sub")).toBeTruthy();
  expect(quota.classList.contains("warn")).toBe(false);
  expect(screen.getByText("暫時忙碌").classList.contains("warn")).toBe(false);
  expect(screen.getByText("由上往下依序使用，失敗時改用下一個。")).toBeTruthy();
  cleanup();
  // 不知道恢復時間就寫「稍後再試」；停用的服務不顯示殘留的暫停狀態。
  view = { ...view, active: "local", services: [
    svc({ id: "gemini", has_key: true, consented: true, enabled: true, health: "quota_exhausted" }),
    svc({ id: "elevenlabs", has_key: true, consented: true, enabled: false, health: "busy" }),
  ] };
  renderIt();
  expect(await screen.findByText("額度用完 · 稍後再試")).toBeTruthy();
  expect(screen.queryByText("暫時忙碌")).toBeNull();
  expect((screen.getByRole("switch", { name: "開啟 ElevenLabs" }) as HTMLInputElement).checked).toBe(false);
});

it("quota_retry_time_is_labelled_retry_not_recovery", async () => {
  const until = todayAt(15, 7);
  view = { ...view, active: "local", services: [
    svc({ id: "gemini", has_key: true, consented: true, enabled: true, health: "quota_exhausted", health_until: until, health_retry: false }),
    newSvc("openai", { health: "quota_exhausted", health_until: until, health_retry: true }),
  ] };
  renderIt();
  expect(await screen.findByText("額度用完 · 約 15:07 恢復")).toBeTruthy();
  expect(screen.getByText("額度用完 · 15:07 再試")).toBeTruthy();
});

it("connection_check_success_refreshes_cleared_attention", async () => {
  view = { ...view, active: "local", services: [
    svc({ id: "gemini", has_key: true, consented: true, enabled: true, health: "needs_attention", health_reason: "permission" }),
  ] };
  renderIt();
  expect(await screen.findByText("需要處理")).toBeTruthy();
  const base = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (cmd: string, args: never) => {
    if (cmd === "check_stt_service") { view = { ...view, services: view.services.map((s) => ({ ...s, health: null, health_reason: null })) }; return "連線正常"; }
    return base(cmd, args);
  });
  fireEvent.click(screen.getByRole("button", { name: "測試連線" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("check_stt_service", { id: "gemini" }));
  await waitFor(() => expect(screen.queryByText("需要處理")).toBeNull());
  expect(screen.getByText("連線正常")).toBeTruthy();
});

it("connection_check_shows_result_inline_and_disables_while_running", async () => {
  view = { ...view, active: "gemini", services: [svc({ id: "gemini", has_key: true, consented: true, enabled: true })] };
  renderIt();
  await screen.findByRole("button", { name: "測試連線" });
  const base = invoke.getMockImplementation()!;
  let release: (v: string) => void = () => {};
  invoke.mockImplementation(async (cmd: string, args: never) =>
    cmd === "check_stt_service" ? new Promise<string>((r) => { release = r; }) : base(cmd, args));
  fireEvent.click(screen.getByRole("button", { name: "測試連線" }));
  const running = await screen.findByRole("button", { name: "測試中…" });
  expect((running as HTMLButtonElement).disabled).toBe(true);
  await act(async () => { release("連線正常"); });
  expect(await screen.findByText("連線正常")).toBeTruthy();
  // 失敗訊息顯示在同一位置。
  invoke.mockImplementation(async (cmd: string, args: never) => {
    if (cmd === "check_stt_service") throw "金鑰無效";
    return base(cmd, args);
  });
  fireEvent.click(screen.getByRole("button", { name: "測試連線" }));
  expect(await screen.findByText("金鑰無效")).toBeTruthy();
  expect(screen.queryByText("連線正常")).toBeNull();
});

it("needs_attention_changes_key_hint", async () => {
  view = { ...view, active: "local", services: [
    svc({ id: "gemini", has_key: true, consented: true, enabled: true, health: "needs_attention", health_reason: "auth" }),
    svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true, health: "needs_attention", health_reason: "permission" }),
  ] };
  renderIt();
  const tags = await screen.findAllByText("需要處理");
  expect(tags).toHaveLength(2);
  expect(tags.every((t) => t.classList.contains("warn") && t.closest(".svc-sub"))).toBe(true);
  expect(screen.getByText("金鑰無效，更換後按測試連線")).toBeTruthy();
  expect(screen.getByText("權限不足，調整後按測試連線重新開啟")).toBeTruthy();
  expect(screen.queryByText("免費方案 · 未在 Google 綁定付款就不會收費")).toBeNull();
});

it("returns focus before collapsing cloud and local details", async () => {
  view = { ...view, services: [svc({ id: "gemini", has_key: true, consented: true })] };
  render(<SttServices localSub="Large v3" localReady localDetail={<button>本機模型</button>} />);
  const cloudToggle = await screen.findByRole("button", { name: "展開 Google Gemini 設定" });
  const localToggle = screen.getByRole("button", { name: "展開 本機模型設定" });
  expect(document.querySelectorAll(".svc-detail-clip[inert]")).toHaveLength(2);
  fireEvent.click(cloudToggle);
  // 焦點在展開區裡時點標題列收合，焦點交回箭頭。
  screen.getByRole("button", { name: "測試連線" }).focus();
  fireEvent.click(document.querySelector(".svc-item")!);
  expect(document.activeElement).toBe(cloudToggle);
  fireEvent.click(localToggle);
  screen.getByRole("button", { name: "本機模型" }).focus();
  fireEvent.click(localToggle);
  expect(document.activeElement).toBe(localToggle);
  expect(document.querySelectorAll(".svc-detail-clip[inert]")).toHaveLength(2);
});

it("shows one static sentence and leaves the failover acknowledgement to the home banner", async () => {
  view = { ...view, failover_ack: false, services: [
    svc({ id: "gemini", has_key: true, consented: true, enabled: true, health: "quota_exhausted" }),
    svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true }),
  ] };
  renderIt();
  expect(await screen.findByText("由上往下依序使用，失敗時改用下一個。")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "知道了" })).toBeNull();
  expect(screen.queryByText(/知道了/)).toBeNull();
  expect(invoke).not.toHaveBeenCalledWith("ack_stt_failover", expect.anything());
});

it("rolls back rejected ordering before another mutation", async () => {
  view = { ...view, services: [svc({ id: "gemini", enabled: true, has_key: true, consented: true }), svc({ id: "elevenlabs", enabled: true, has_key: true, consented: true })] };
  const original = invoke.getMockImplementation()!;
  let reject = true;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "update_stt_services" && reject) throw new Error("無法儲存順序");
    return original(cmd, args);
  });
  renderIt();
  fireEvent.keyDown(await screen.findByRole("button", { name: /ElevenLabs：拖曳/ }), { key: "ArrowUp" });
  await screen.findByRole("alert");
  expect([...document.querySelectorAll(".svc-card:not(.is-local) .svc-name")].map((n) => n.textContent)).toEqual(["Google Gemini", "ElevenLabs"]);
  reject = false;
  fireEvent.click(screen.getByRole("switch", { name: "開啟 ElevenLabs" }));
  await waitFor(() => expect(invoke).toHaveBeenLastCalledWith("update_stt_services", { services: [{ id: "gemini", enabled: true }, { id: "elevenlabs", enabled: false }] }));
});

it("blocks keyboard ordering while locked or a save is pending", async () => {
  view = { ...view, services: [svc({ id: "gemini" }), svc({ id: "elevenlabs" })] };
  const mounted = render(<SttServices localSub="Whisper" localReady locked />);
  const grip = await screen.findByRole("button", { name: /ElevenLabs：拖曳/ });
  fireEvent.keyDown(grip, { key: "ArrowUp" });
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "update_stt_services")).toHaveLength(0);
  mounted.rerender(<SttServices localSub="Whisper" localReady />);
  let finish!: (v: SttServicesView) => void;
  invoke.mockImplementation((cmd) => cmd === "update_stt_services" ? new Promise((resolve) => { finish = resolve; }) : Promise.resolve(view));
  fireEvent.keyDown(grip, { key: "ArrowUp" });
  fireEvent.keyDown(grip, { key: "ArrowDown" });
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "update_stt_services")).toHaveLength(1);
  finish(view);
  await waitFor(() => expect((screen.getByRole("button", { name: /加入雲端服務/ }) as HTMLButtonElement).disabled).toBe(false));
});

it("refreshes health when dictation unlocks without losing a key draft", async () => {
  view = { ...view, services: [svc({ id: "gemini", health: "needs_attention", enabled: true })] };
  const mounted = render(<SttServices localSub="Whisper" localReady />);
  await screen.findByText("需要處理");
  fireEvent.change(screen.getByLabelText("Google Gemini 金鑰"), { target: { value: "draft-not-real" } });
  mounted.rerender(<SttServices localSub="Whisper" localReady locked />);
  view = { ...view, active: "gemini", services: [svc({ id: "gemini", enabled: true, has_key: false, consented: true })] };
  mounted.rerender(<SttServices localSub="Whisper" localReady />);
  await waitFor(() => expect(screen.queryByText("需要處理")).toBeNull());
  expect((screen.getByLabelText("Google Gemini 金鑰") as HTMLInputElement).value).toBe("draft-not-real");
});

it("Escape closes only the panel, cancels the dialog default and returns focus", async () => {
  renderIt();
  const add = await screen.findByRole("button", { name: /加入雲端服務/ });
  fireEvent.click(add);
  expect(add.getAttribute("aria-expanded")).toBe("true");
  expect(cancelDialog().defaultPrevented).toBe(true);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(add.getAttribute("aria-expanded")).toBe("false");
  await waitFor(() => expect(document.activeElement).toBe(add));
});

it("periodically refreshes health and ignores a query older than a successful mutation", async () => {
  let poll!: () => void;
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  const originalInterval = window.setInterval.bind(window);
  vi.spyOn(window, "setInterval").mockImplementation((handler, delay, ...args) => {
    if (delay !== 5000) return originalInterval(handler, delay, ...args) as unknown as ReturnType<typeof window.setInterval>;
    poll = handler as () => void;
    return 123 as unknown as ReturnType<typeof window.setInterval>;
  });
  view = { ...view, services: [svc({ id: "gemini", enabled: true, has_key: true, consented: true, health: "busy" })] };
  renderIt();
  await screen.findByText("暫時忙碌");
  view = { ...view, active: "gemini", services: [svc({ id: "gemini", enabled: true, has_key: true, consented: true })] };
  await act(async () => { poll(); });
  expect(screen.queryByText("暫時忙碌")).toBeNull();
  const oldView = view;
  let finish!: (v: SttServicesView) => void;
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((cmd, args) => cmd === "get_stt_services" ? new Promise((resolve) => { finish = resolve; }) : original(cmd, args));
  act(() => { poll(); });
  fireEvent.click(screen.getByRole("switch", { name: "開啟 Google Gemini" }));
  await waitFor(() => expect((screen.getByRole("switch", { name: "開啟 Google Gemini" }) as HTMLInputElement).disabled).toBe(false));
  await act(async () => { finish(oldView); });
  expect((screen.getByRole("switch", { name: "開啟 Google Gemini" }) as HTMLInputElement).checked).toBe(false);
});

it("does not save a delayed pointer reorder after unmount", async () => {
  view = { ...view, services: [svc({ id: "gemini" }), svc({ id: "elevenlabs" })] };
  const mounted = renderIt();
  await screen.findByRole("button", { name: /Google Gemini：拖曳/ });
  const cards = [...document.querySelectorAll<HTMLElement>(".svc-card:not(.is-local)")];
  cards.forEach((card, i) => {
    Object.defineProperty(card, "offsetTop", { value: i * 60 });
    Object.defineProperty(card, "offsetHeight", { value: 60 });
  });
  vi.useFakeTimers();
  try {
    const head = cards[0].querySelector(".svc-item")!;
    fireEvent.pointerDown(head, { button: 0, clientY: 0, pointerId: 1 });
    fireEvent.pointerMove(head, { clientY: 60, pointerId: 1 });
    fireEvent.pointerUp(head, { clientY: 60, pointerId: 1 });
    mounted.unmount();
    await act(async () => { await vi.advanceTimersByTimeAsync(240); });
    expect(invoke.mock.calls.filter(([cmd]) => cmd === "update_stt_services")).toHaveLength(0);
  } finally { vi.useRealTimers(); }
});

it("shows Groq with two models, its billing line verbatim, and toggles its dictionary option", async () => {
  view = { ...view, services: [newSvc("groq")], active: "groq" };
  renderIt();
  expect(await screen.findByText("免費方案 · 每天最多 8 小時音訊、2,000 次；升級 Developer 方案才要綁付款方式")).toBeTruthy();
  expect((screen.getByRole("combobox", { name: "Groq 模型" }) as HTMLSelectElement).options).toHaveLength(2);
  expect(screen.getByText("傳送字典詞彙以提高專有名詞辨識率。")).toBeTruthy();
  expect(screen.queryByText(/最多 100 個/)).toBeNull();
  expect(screen.queryByRole("switch", { name: "去除口語贅詞" })).toBeNull();
  fireEvent.click(screen.getByRole("switch", { name: "使用字典詞彙" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_stt_service_option", { id: "groq", option: "use_keyterms", value: true }));
});

it("shows each new service's own dictionary note and billing line", async () => {
  view = { ...view, services: [newSvc("mistral"), newSvc("deepgram"), newSvc("openai")], active: "mistral" };
  renderIt();
  // 同意提醒已移到「新增服務」的確認步驟（另有測試）；已同意的展開區不再重複。
  expect(await screen.findByText("傳送最多 50 個字典詞彙以提高專有名詞辨識率；Deepgram 每分鐘加收約 US$0.0013。")).toBeTruthy();
  expect(screen.getByText("依用量計費 · 每分鐘 US$0.0035；需先在 Mistral 儲值")).toBeTruthy();
  expect(screen.getByText("註冊贈送 US$200 · 用完才需付費")).toBeTruthy();
  // 已下架的 mini 不再列價格。
  expect(screen.getByText("依用量計費 · GPT Transcribe 約每分鐘 US$0.0045")).toBeTruthy();
  expect(screen.getByText("不保留")).toBeTruthy();
});

it("states data use the same way as the add-service panel, dated with the last check", async () => {
  view = { ...view, services: [svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true }), newSvc("mistral")], active: "elevenlabs" };
  renderIt();
  // 與 stt/guide.rs（VERIFIED_ON 2026-12-06）同一份查證結果。
  expect(await screen.findByText("可在 ElevenLabs 帳號設定關閉「資料用於訓練」")).toBeTruthy();
  expect(screen.getByText("免費模式可能拿來訓練，付費方案官方文件未說明是否預設使用；都可在 Mistral 後台關閉").className).toBe("warn");
  expect(screen.queryByText("尚未確認")).toBeNull();
  expect(screen.getAllByText(/（2026 年 12 月）$/)).toHaveLength(2);
});

const writeCalls = () => invoke.mock.calls.filter(([cmd]) => cmd === "update_stt_services" || cmd === "set_stt_service_consent");

it("asks for consent inside the panel before adding Groq, and does nothing until confirmed", async () => {
  renderIt();
  fireEvent.click(await screen.findByRole("button", { name: /加入雲端服務/ }));
  fireEvent.click(addIn("Groq"));
  expect(screen.getByText("加入 Groq")).toBeTruthy();
  expect(screen.getByText("音訊將傳送至 Groq 辨識。")).toBeTruthy();
  // 網域放在服務列的「資料如何處理」；確認對話框只有取消與加入，焦點預設在取消。
  expect(screen.queryByText(/api\.groq\.com/)).toBeNull();
  expect(screen.queryByRole("button", { name: "關閉" })).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "取消" }));
  expect(writeCalls()).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "加入" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_stt_service_consent", { id: "groq", consented: true }));
  const order = writeCalls().map(([cmd]) => cmd);
  expect(order).toEqual(["update_stt_services", "set_stt_service_consent"]);
  expect(invoke).toHaveBeenCalledWith("update_stt_services", { services: [{ id: "groq", enabled: false }] });
});

it("cancel and Escape in the confirm step go back to the list without any command", async () => {
  renderIt();
  const add = await screen.findByRole("button", { name: /加入雲端服務/ });
  fireEvent.click(add);
  fireEvent.click(addIn("Groq"));
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(guideRow("Groq")).toBeTruthy();
  expect(screen.queryByText("加入 Groq")).toBeNull();
  fireEvent.click(addIn("Groq"));
  expect(cancelDialog().defaultPrevented).toBe(true);
  expect(screen.queryByText("加入 Groq")).toBeNull();
  expect(guideRow("Groq")).toBeTruthy();
  expect(add.getAttribute("aria-expanded")).toBe("true");
  expect(writeCalls()).toHaveLength(0);
});

it("shows Mistral's own warning in the confirm step; Deepgram no longer warns about English", async () => {
  renderIt();
  fireEvent.click(await screen.findByRole("button", { name: /加入雲端服務/ }));
  fireEvent.click(addIn("Mistral"));
  expect(screen.getByText("預設可能用於改進 Mistral 模型，可在 Mistral 後台的 Privacy 關閉。")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  fireEvent.click(addIn("Deepgram"));
  expect(screen.getByText("音訊將傳送至 Deepgram 辨識。")).toBeTruthy();
  // 改用多語模式後英文句不再漏掉（2026-11-29 實測），不再提醒。
  expect(screen.queryByText(/英文可能不會被辨識/)).toBeNull();
});

it("a consented service has no audio-consent switch but keeps 資料如何處理; an unconsented one keeps the switch", async () => {
  view = { ...view, services: [newSvc("groq"), newSvc("openai", { consented: false, enabled: false })] };
  renderIt();
  await screen.findByRole("switch", { name: "開啟 Groq" });
  expect(screen.queryByRole("switch", { name: "允許傳送音訊至 Groq" })).toBeNull();
  expect(screen.getAllByRole("button", { name: /資料如何處理/ })).toHaveLength(2);
  expect(screen.getByRole("switch", { name: "允許傳送音訊至 OpenAI" })).toBeTruthy();
});

it("keeps the added row, the legacy consent switch and the error when recording consent fails", async () => {
  const base = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (cmd, args) => {
    if (cmd === "set_stt_service_consent") throw new Error("寫入同意失敗");
    return base(cmd, args);
  });
  renderIt();
  fireEvent.click(await screen.findByRole("button", { name: /加入雲端服務/ }));
  fireEvent.click(addIn("ElevenLabs"));
  fireEvent.click(screen.getByRole("button", { name: "加入" }));
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toContain("寫入同意失敗");
  expect(await screen.findByRole("button", { name: "收合 ElevenLabs 設定" })).toBeTruthy();
  expect(screen.getByRole("switch", { name: "允許傳送音訊至 ElevenLabs" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "加入雲端服務" }));
  // 已加入的服務仍列在面板裡供比較，但不能再加一次。
  expect(within(guideRow("ElevenLabs")).queryByRole("button", { name: "加入" })).toBeNull();
  expect(within(guideRow("ElevenLabs")).getByText("已加入")).toBeTruthy();
});

it("quota_times_beyond_today_show_the_day", async () => {
  const at = (days: number, h: number, m: number) => { const d = new Date(); d.setDate(d.getDate() + days); d.setHours(h, m, 0, 0); return d; };
  const later = at(6, 8, 0);
  view = { ...view, active: "local", services: [
    svc({ id: "gemini", has_key: true, consented: true, enabled: true, health: "quota_exhausted", health_until: at(1, 16, 0).toISOString() }),
    newSvc("openai", { health: "quota_exhausted", health_until: later.toISOString(), health_retry: true }),
  ] };
  renderIt();
  expect(await screen.findByText("額度用完 · 約 明天 16:00 恢復")).toBeTruthy();
  expect(screen.getByText(`額度用完 · ${later.getMonth() + 1}月${later.getDate()}日 08:00 再試`)).toBeTruthy();
});

it("shows_remaining_quota_and_refreshes_it_on_open", async () => {
  const reset = new Date(); reset.setDate(reset.getDate() + 6);
  view = { ...view, active: "elevenlabs", services: [
    svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true, quota: { remaining: 8120.6, limit: 10000, unit: "credits", resets_at: reset.toISOString() } }),
    newSvc("deepgram", { quota: { remaining: 18.5, limit: null, unit: "usd", resets_at: null } }),
    // 額度用完時由狀態標籤說明，副標不重複寫「剩餘 0」。
    newSvc("groq", { health: "quota_exhausted", quota: { remaining: 0, limit: null, unit: "usd", resets_at: null } }),
  ] };
  renderIt();
  expect(await screen.findByText(`Scribe v2 · 剩餘 8,120 點 · ${reset.getMonth() + 1}月${reset.getDate()}日重置`)).toBeTruthy();
  expect(screen.getByText("Nova-3 · 剩餘 US$18.50")).toBeTruthy();
  expect(screen.queryByText(/剩餘 US\$0/)).toBeNull();
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("refresh_stt_quota"));
});

it("explains_quota_lookup_and_missing_permission_in_data_section", async () => {
  view = { ...view, active: "elevenlabs", services: [
    svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true, quota_error: "no_permission" }),
    svc({ id: "gemini", has_key: true, consented: true, enabled: true }),
  ] };
  renderIt();
  const row = (await screen.findByText("ElevenLabs")).closest(".svc-card") as HTMLElement;
  fireEvent.click(within(row).getByText("ElevenLabs"));
  fireEvent.click(await within(row).findByRole("button", { name: /資料如何處理/ }));
  expect(within(row).getByText(/不送音訊、不扣額度/)).toBeTruthy();
  expect(within(row).getByText("目前查不到：到 ElevenLabs 編輯金鑰，開啟 User 的 Read 權限")).toBeTruthy();
  // 不能查額度的服務不顯示這一列。
  const gemini = screen.getByText("Google Gemini").closest(".svc-card") as HTMLElement;
  expect(within(gemini).queryByText("查詢額度")).toBeNull();
});

it("quota_balance_edge_cases", async () => {
  const past = new Date(Date.now() - 3600e3).toISOString();
  view = { ...view, active: "local", services: [
    // 還剩 120 點但長錄音被拒：狀態寫額度用完，副標仍顯示餘額。
    svc({ id: "elevenlabs", has_key: true, consented: true, enabled: true, health: "quota_exhausted", quota: { remaining: 120, limit: 10000, unit: "credits", resets_at: null } }),
    // 查到 US$0 但還沒被拒：照實顯示。
    newSvc("deepgram", { quota: { remaining: 0, limit: null, unit: "usd", resets_at: null } }),
    // 重置時間已過：舊數字不顯示。
    newSvc("groq", { quota: { remaining: 50, limit: null, unit: "credits", resets_at: past } }),
  ] };
  renderIt();
  const subs = () => [...document.querySelectorAll(".svc-sub")].map((n) => n.textContent);
  await waitFor(() => expect(subs()).toContain("Scribe v2 · 剩餘 120 點 · 額度用完 · 稍後再試"));
  expect(subs()).toContain("Nova-3 · 剩餘 US$0.00");
  expect(screen.queryByText(/剩餘 50 點/)).toBeNull();
});

it("quota_refresh_runs_once_per_open_even_when_lock_changes", async () => {
  const { rerender } = render(<SttServices localSub="x" localReady locked={false} />);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("refresh_stt_quota"));
  rerender(<SttServices localSub="x" localReady locked />);
  rerender(<SttServices localSub="x" localReady locked={false} />);
  await act(async () => { await Promise.resolve(); });
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "refresh_stt_quota")).toHaveLength(1);
});

/** 攔下 5 秒一次的輪詢，讓測試自己決定何時觸發。 */
const capturePoll = () => {
  const box: { poll: () => void } = { poll: () => undefined };
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  const originalInterval = window.setInterval.bind(window);
  vi.spyOn(window, "setInterval").mockImplementation((handler, delay, ...args) => {
    if (delay !== 5000) return originalInterval(handler, delay, ...args) as unknown as ReturnType<typeof window.setInterval>;
    box.poll = handler as () => void;
    return 123 as unknown as ReturnType<typeof window.setInterval>;
  });
  return box;
};
/** 讓 get_stt_services 停住，回傳放行函式。 */
const holdNextQuery = () => {
  const gate: { finish: (v: SttServicesView) => void } = { finish: () => undefined };
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((cmd, args) => {
    if (cmd !== "get_stt_services") return original(cmd, args);
    invoke.mockImplementation(original);
    return new Promise((resolve) => { gate.finish = resolve; });
  });
  return gate;
};

it("keeps and saves a dropped order even when a poll lands during the drop animation", async () => {
  const box = capturePoll();
  view = { ...view, services: [svc({ id: "gemini" }), svc({ id: "elevenlabs" })] };
  renderIt();
  await screen.findByRole("button", { name: /Google Gemini：拖曳/ });
  const oldView = view;
  const cards = [...document.querySelectorAll<HTMLElement>(".svc-card:not(.is-local)")];
  cards.forEach((card, i) => {
    Object.defineProperty(card, "offsetTop", { value: i * 60 });
    Object.defineProperty(card, "offsetHeight", { value: 60 });
  });
  // 放開之前就送出的輪詢，在落位動畫期間才回來（內容是舊順序）。
  const inflight = holdNextQuery();
  act(() => { box.poll(); });
  vi.useFakeTimers();
  try {
    const head = cards[0].querySelector(".svc-item")!;
    fireEvent.pointerDown(head, { button: 0, clientY: 0, pointerId: 1 });
    fireEvent.pointerMove(head, { clientY: 60, pointerId: 1 });
    fireEvent.pointerUp(head, { clientY: 60, pointerId: 1 });
    await act(async () => { inflight.finish(oldView); await vi.advanceTimersByTimeAsync(100); });
    // 落位期間又輪到一次輪詢。
    await act(async () => { box.poll(); await vi.advanceTimersByTimeAsync(140); });
  } finally { vi.useRealTimers(); }
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("update_stt_services", { services: [{ id: "elevenlabs", enabled: false }, { id: "gemini", enabled: false }] }));
  const names = () => [...document.querySelectorAll(".svc-card:not(.is-local) .svc-name")].map((n) => n.textContent);
  await waitFor(() => expect(names()).toEqual(["ElevenLabs", "Google Gemini"]));
});

it("ignores a poll sent before a connection check that returns after it", async () => {
  const box = capturePoll();
  view = { ...view, active: "local", services: [
    svc({ id: "gemini", has_key: true, consented: true, enabled: true, health: "needs_attention", health_reason: "permission" }),
  ] };
  renderIt();
  const oldView = view;
  await screen.findByRole("switch", { name: "開啟 Google Gemini" });
  const base = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (cmd: string, args: never) => {
    if (cmd === "check_stt_service") { view = { ...view, services: view.services.map((s) => ({ ...s, health: null, health_reason: null })) }; return "連線正常"; }
    return base(cmd, args);
  });
  const stale = holdNextQuery();
  act(() => { box.poll(); });
  fireEvent.click(screen.getByRole("button", { name: "測試連線" }));
  expect(await screen.findByText("連線正常")).toBeTruthy();
  await act(async () => { stale.finish(oldView); });
  expect(document.querySelector(".svc-card")!.textContent).not.toContain("需要處理");
});
