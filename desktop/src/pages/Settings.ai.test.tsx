import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import Settings from "./Settings";
import type { CommandError, LlmConfig, MicLevel, Status } from "../types";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
afterEach(() => { cleanup(); invoke.mockReset(); });
const gemini = {provider:"custom",model:"gemini-3.5-flash-lite",base_url:"https://generativelanguage.googleapis.com/v1beta/openai"};
const intent = {polish_mode:"intent" as const,intent_consent_valid:true};
const status = {input_devices:[],dictation_state:"idle",model_id:"tiny",model_label:"Tiny",model_present:false,history_enabled:true,context_enabled:true,revert_raw_hotkey:"Ctrl+Option+R"} as unknown as Status;
const renderAi = () => render(<Settings initialSection="ai" textSize={100} onTextSizeChange={vi.fn()} status={status} mic={{level:0,active:false} as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
function mockSettings(patch: Partial<LlmConfig> = {}, failure?: string | CommandError) {
  const llm: LlmConfig = {provider:"off",model:"",base_url:"",has_key:false,apple_status:0,polish_mode:"raw",local_only:true,intent_consent_valid:false,rewrite_consent_valid:false,intent_cursor_context:false,cloud_consent_valid:false,...patch};
  const derive = () => {
    llm.execution_location = llm.provider === "apple" ? "on_device" : llm.provider === "custom" ? "cloud" : "none";
    llm.endpoint_origin = llm.provider === "custom" ? new URL(llm.base_url || "https://invalid.example").origin : null;
    llm.blocked_reason = llm.provider === "off" ? "provider_missing" : llm.execution_location === "cloud" && llm.local_only ? "local_only" : null;
    llm.effective_mode = llm.blocked_reason ? "raw" : llm.polish_mode;
    return {...llm};
  };
  invoke.mockImplementation(async (cmd, args = {}) => {
    if (cmd === "get_llm_config") return derive();
    if (cmd === "get_stt_services") return {services:[],active:"local",last_error:null};
    if (cmd === "list_models") return [{id:"tiny",label:"Tiny",size_mb:75,available:true,downloaded:false,active:true,downloading:false}];
    if (["list_builtin_llms","get_dictionary"].includes(cmd)) return [];
    if (cmd === "set_llm_config") {
      if (args.provider === "custom" && new URL(args.baseUrl || "https://invalid.example").origin !== llm.endpoint_origin) { llm.cloud_consent_valid = false; llm.rewrite_consent_valid = false; }
      Object.assign(llm,{provider:args.provider,model:args.model,base_url:args.baseUrl}); return derive();
    }
    if (cmd === "set_polish_mode") { Object.assign(llm,{polish_mode:args.mode,intent_consent_valid:llm.intent_consent_valid || (args.mode === "intent" && args.confirmed)}); return derive(); }
    if (cmd === "set_local_only") { Object.assign(llm,{local_only:args.enabled,cloud_consent_valid:!args.enabled && args.confirmed}); return derive(); }
    if (cmd === "set_llm_key") { llm.has_key = Boolean(args.key); return null; }
    if (cmd === "set_rewrite_consent") { llm.rewrite_consent_valid = args.confirmed; return derive(); }
    if (cmd === "test_polish") { if (failure) throw typeof failure === "string" ? new Error(failure) : failure; return "禮拜四見。"; }
    return null;
  });
  return llm;
}
const aiSwitch = () => screen.getByRole("switch",{name:"AI 整理"});
const confirmButton = (name: "開啟 AI 整理" | "確認傳送") => screen.getByRole("button",{name}) as HTMLButtonElement;
const testButton = () => screen.getByRole("button",{name:"測試連線"}) as HTMLButtonElement;

it("turning AI on is the consent: one confirmation discloses the destination and grants transfer and behavior", async () => {
  const llm = mockSettings(); renderAi();
  await waitFor(() => expect((aiSwitch() as HTMLInputElement).disabled).toBe(false));
  expect(screen.queryByLabelText("AI 整理服務")).toBeNull();
  expect(screen.queryByText("進階")).toBeNull();
  fireEvent.click(aiSwitch());
  expect(screen.getByText("開啟「AI 整理」？")).toBeTruthy();
  expect(screen.getByText("選好服務後，這裡會寫明文字送到哪裡。")).toBeTruthy();
  expect(confirmButton("開啟 AI 整理").disabled).toBe(true);
  expect(screen.queryByRole("switch",{name:/資料傳送/})).toBeNull();
  fireEvent.change(screen.getByLabelText("AI 整理服務"),{target:{value:"gemini"}});
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_llm_config",expect.objectContaining({provider:"custom",model:gemini.model,baseUrl:gemini.base_url,confirmed:false})));
  await waitFor(() => expect(confirmButton("開啟 AI 整理").disabled).toBe(false));
  // 揭露送到哪裡、送什麼、翻譯共用、免費方案警語；按下前什麼都還沒同意。
  const panel = screen.getByRole("region",{name:"開啟「AI 整理」？"});
  expect(panel.textContent).toContain("Google Gemini");
  expect(panel.textContent).toContain("App 類別");
  expect(panel.textContent).toContain("翻譯也用這個服務");
  expect(panel.textContent).toContain("免費方案的內容可能用於改進 Google 產品");
  expect(llm.local_only).toBe(true);
  expect(llm.intent_consent_valid).toBe(false);
  expect(screen.getByLabelText("AI 整理服務").closest("details")).toBeNull();
  expect(screen.queryByLabelText("AI 整理服務網址")).toBeNull();
  expect(screen.getByText(/R 換回原文/)).toBeTruthy();
  fireEvent.click(confirmButton("開啟 AI 整理"));
  await waitFor(() => expect(llm.intent_consent_valid).toBe(true));
  expect(invoke).toHaveBeenCalledWith("set_local_only",{enabled:false,confirmed:true});
  expect(invoke).toHaveBeenCalledWith("set_polish_mode",{mode:"intent",confirmed:true});
  expect(llm.cloud_consent_valid).toBe(true);
  expect(await screen.findByText("還差：貼上金鑰")).toBeTruthy();
  fireEvent.change(screen.getByLabelText("AI 整理金鑰"),{target:{value:"fake-test-key"}});
  fireEvent.click(screen.getByRole("button",{name:"儲存"}));
  await screen.findByText("已儲存在鑰匙圈");
  expect(invoke).toHaveBeenCalledWith("set_llm_key",{key:"fake-test-key"});
  expect(invoke).not.toHaveBeenCalledWith("test_polish");
  await waitFor(() => expect(testButton().disabled).toBe(false));
  fireEvent.click(testButton());
  await waitFor(() => expect(screen.queryByText(/^還差：/)).toBeNull());
  expect(screen.getByText("✓ 禮拜四見。",{selector:"span"})).toBeTruthy();
  // 關閉 AI 整理＝收回傳送同意。
  fireEvent.click(aiSwitch());
  await waitFor(() => expect(llm.local_only).toBe(true));
  expect(llm.effective_mode).toBe("raw");
});
it("discloses the actual endpoint host for other compatible services and has no Gemini warning", async () => {
  mockSettings({provider:"custom",model:"m",base_url:"https://llm.example.org/v1",...intent,has_key:true}); renderAi();
  const panel = await screen.findByRole("region",{name:"把文字傳到 llm.example.org？"});
  expect(panel.textContent).not.toContain("Google");
  expect(screen.queryByRole("button",{name:"取消"})).toBeNull();
  fireEvent.click(confirmButton("確認傳送"));
  await waitFor(() => expect(testButton().disabled).toBe(false));
  expect(invoke).toHaveBeenCalledWith("set_local_only",{enabled:false,confirmed:true});
  expect(invoke).not.toHaveBeenCalledWith("set_polish_mode",expect.anything());
  expect(screen.queryByRole("region",{name:/把文字傳到/})).toBeNull();
});
it("grants and revokes only independent selection consent", async () => {
  const llm = mockSettings({...gemini,...intent,has_key:true,local_only:false,cloud_consent_valid:true}); renderAi();
  const box = await screen.findByRole("switch",{name:"改寫選取文字"});
  expect(screen.getByText("選取文字後按住 ⌃⌥Space，說要怎麼改。")).toBeTruthy();
  expect(screen.queryByText(/原文不存進歷史/)).toBeNull();
  await waitFor(() => expect((box as HTMLInputElement).disabled).toBe(false));
  // 開啟＝同意：先在確認面板寫出會送什麼、送到哪裡，取消就什麼都不改。
  fireEvent.click(box);
  const panel = screen.getByRole("region",{name:"開啟「改寫選取文字」？"});
  expect(panel.textContent).toContain("Google Gemini"); expect(panel.textContent).toContain("原文不存進歷史");
  expect(invoke).not.toHaveBeenCalledWith("set_rewrite_consent",expect.anything());
  fireEvent.click(within(panel).getByRole("button",{name:"取消"}));
  expect(screen.queryByRole("region",{name:"開啟「改寫選取文字」？"})).toBeNull();
  expect((box as HTMLInputElement).checked).toBe(false);
  fireEvent.click(box);
  fireEvent.click(within(screen.getByRole("region",{name:"開啟「改寫選取文字」？"})).getByRole("button",{name:"開啟"}));
  await waitFor(() => expect(llm.rewrite_consent_valid).toBe(true));
  expect(invoke).toHaveBeenCalledWith("set_rewrite_consent",{confirmed:true});
  expect(screen.queryByRole("region",{name:"開啟「改寫選取文字」？"})).toBeNull();
  fireEvent.click(box); await waitFor(() => expect(llm.rewrite_consent_valid).toBe(false));
  expect(invoke).toHaveBeenCalledWith("set_rewrite_consent",{confirmed:false});
  expect(llm.cloud_consent_valid).toBe(true);
});
it("turns AI off to raw/local-only while keeping service and saved key", async () => {
  const llm = mockSettings({...gemini,...intent,has_key:true,local_only:false,cloud_consent_valid:true}); renderAi();
  await waitFor(() => expect((aiSwitch() as HTMLInputElement).checked).toBe(true));
  fireEvent.click(aiSwitch()); await waitFor(() => expect(llm.polish_mode).toBe("raw"));
  expect(llm.local_only).toBe(true); expect(llm.has_key).toBe(true); expect(llm.provider).toBe("custom");
  expect(screen.queryByLabelText("AI 整理服務")).toBeNull();
});
it("needs neither cloud key nor transmission consent for available Apple Intelligence", async () => {
  mockSettings({provider:"apple",...intent}); renderAi();
  expect(await screen.findByText("使用 Apple Intelligence，文字留在這台 Mac。")).toBeTruthy();
  expect(screen.queryByLabelText("AI 整理金鑰")).toBeNull();
  expect(screen.queryByRole("region",{name:/把文字傳到/})).toBeNull();
  expect(screen.queryByRole("switch",{name:"改寫選取文字"})).toBeNull();
  expect(testButton().disabled).toBe(false);
});
it("revokes consent and readiness when switching to another compatible service", async () => {
  const llm = mockSettings({...gemini,...intent,has_key:true,local_only:false,cloud_consent_valid:true,rewrite_consent_valid:true}); renderAi();
  await screen.findByRole("button",{name:"測試連線"});
  fireEvent.change(screen.getByLabelText("AI 整理服務"),{target:{value:"custom"}});
  await waitFor(() => expect(llm.base_url).toBe(""));
  await waitFor(() => expect((screen.getByLabelText("AI 整理服務") as HTMLSelectElement).disabled).toBe(false));
  expect(llm.local_only).toBe(true); expect(llm.cloud_consent_valid).toBe(false); expect(llm.rewrite_consent_valid).toBe(false);
  expect(testButton().disabled).toBe(true);
  expect(screen.getByText("還差：設定服務網址與模型")).toBeTruthy();
  // 填好網址後要重新確認傳送到新的地方。
  fireEvent.change(screen.getByLabelText("AI 整理服務網址"),{target:{value:"https://llm.example.org/v1"}});
  fireEvent.change(screen.getByLabelText("AI 整理模型"),{target:{value:"m"}});
  expect(await screen.findByRole("region",{name:"把文字傳到 llm.example.org？"})).toBeTruthy();
  expect(llm.cloud_consent_valid).toBe(false);
});
it.each([
  ["raw_mode", "RAW 模式不會呼叫整理引擎；請先選擇 CLEAN 或 ORGANIZE"],
  ["blocked", "目前安全退回 RAW：intent_consent_required"],
  ["fallback", "整理失敗，已安全退回原文：Some(GuardRejected)"],
])("falls back to the generic copy for non-diagnostic code %s", async (code, message) => {
  mockSettings({...gemini,...intent,has_key:true,local_only:false,cloud_consent_valid:true},{code,message}); renderAi();
  fireEvent.click(await screen.findByRole("button",{name:"測試連線"}));
  expect(await screen.findByRole("alert")).toHaveProperty("textContent","連線失敗：無法連線，請確認服務設定與網路後再試。");
});
it("does not classify a legacy string rejection by its wording", async () => {
  mockSettings({...gemini,...intent,has_key:true,local_only:false,cloud_consent_valid:true},"401 invalid key 金鑰無效"); renderAi();
  fireEvent.click(await screen.findByRole("button",{name:"測試連線"}));
  expect(await screen.findByRole("alert")).toHaveProperty("textContent","連線失敗：無法連線，請確認服務設定與網路後再試。");
});
it("keeps actual local-only state on failed consent writes", async () => {
  const llm = mockSettings({...gemini,...intent,has_key:true});
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((cmd,args) => cmd === "set_local_only" && !args.enabled ? Promise.reject(new Error("寫入失敗")) : original(cmd,args));
  renderAi(); fireEvent.click(await screen.findByRole("button",{name:"確認傳送"}));
  await screen.findByRole("alert"); expect(llm.local_only).toBe(true); expect(confirmButton("確認傳送")).toBeTruthy(); expect(testButton().disabled).toBe(true);
});
it("selects local models without downloading until the download button is clicked", async () => {
  mockSettings(); renderAi(); await screen.findByRole("button",{name:"下載"});
  const menu = screen.getByRole("combobox",{name:"語音辨識模型"});
  expect(menu.textContent).toContain("Tiny · 75 MB");
  expect(invoke).not.toHaveBeenCalledWith("download_model",expect.anything());
  expect(screen.queryByText("進階")).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"下載"}));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("download_model",{id:"tiny",activate:true}));
});
it("does not grant transfer when the service URL changed after the panel was shown", async () => {
  const llm = mockSettings({provider:"custom",model:"m",base_url:"https://a.example.org/v1",...intent,has_key:true});
  const original = invoke.getMockImplementation()!;
  let release: () => void = () => {};
  const gate = new Promise<void>(resolve => { release = resolve; });
  invoke.mockImplementation(async (cmd,args) => { if (cmd === "set_llm_config") await gate; return original(cmd,args); });
  renderAi();
  await screen.findByRole("region",{name:"把文字傳到 a.example.org？"});
  fireEvent.change(screen.getByLabelText("AI 整理服務網址"),{target:{value:"https://b.example.org/v1"}});
  fireEvent.click(confirmButton("確認傳送"));
  release();
  expect(await screen.findByText("服務網址剛改過，請確認新的傳送目的地後再按一次。")).toBeTruthy();
  expect(llm.cloud_consent_valid).toBe(false);
  expect(invoke).not.toHaveBeenCalledWith("set_local_only",{enabled:false,confirmed:true});
});
it("re-confirms the behavior too when intent consent itself is no longer valid", async () => {
  const llm = mockSettings({...gemini,polish_mode:"intent",intent_consent_valid:false,has_key:true}); renderAi();
  await screen.findByRole("region",{name:"開啟「AI 整理」？"});
  fireEvent.click(confirmButton("開啟 AI 整理"));
  await waitFor(() => expect(llm.intent_consent_valid).toBe(true));
  expect(llm.cloud_consent_valid).toBe(true);
});
it("asks an intent user whose transfer consent was withdrawn to confirm the destination again", async () => {
  mockSettings({...gemini,...intent,has_key:true}); renderAi();
  const panel = await screen.findByRole("region",{name:"把文字傳到 Google Gemini？"});
  expect(panel.closest("details")).toBeNull();
  expect(screen.getByText("還差：按下方「確認傳送」")).toBeTruthy();
  fireEvent.click(confirmButton("確認傳送")); await waitFor(() => expect(testButton().disabled).toBe(false));
});
it("keeps custom URL and model entry inline when choosing another service", async () => {
  const llm = mockSettings({...gemini,...intent}); renderAi();
  await screen.findByLabelText("AI 整理服務");
  fireEvent.change(screen.getByLabelText("AI 整理服務"),{target:{value:"custom"}});
  await waitFor(() => expect(llm.base_url).toBe(""));
  expect(screen.getByLabelText("AI 整理服務網址").closest("details")).toBeNull();
  expect(screen.getByLabelText("AI 整理模型").closest("details")).toBeNull();
  expect(screen.getByText("還差：設定服務網址與模型")).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith("test_polish");
});
it("only offers tested services: Gemini and other compatible; OpenAI and Apple are not choices", async () => {
  mockSettings({...gemini,...intent,apple_status:0}); renderAi();
  const menu = await screen.findByLabelText("AI 整理服務") as HTMLSelectElement;
  expect(Array.from(menu.options).filter(option => !option.disabled).map(option => option.value)).toEqual(["gemini","custom"]);
});
it("keeps an existing OpenAI setup visible without offering it to others", async () => {
  mockSettings({provider:"custom",model:"gpt-4o-mini",base_url:"https://api.openai.com/v1",...intent}); renderAi();
  const menu = await screen.findByLabelText("AI 整理服務") as HTMLSelectElement;
  await waitFor(() => expect(menu.value).toBe("openai"));
  expect(menu.selectedOptions[0].disabled).toBe(true);
  expect(menu.selectedOptions[0].textContent).toBe("目前：OpenAI");
});
it("discloses an existing cursor-context opt-in instead of incorrectly claiming no screen text", async () => {
  mockSettings({...gemini,...intent,intent_cursor_context:true}); renderAi();
  expect(await screen.findByText(/App 類別和游標前的文字（最多 300 字）/)).toBeTruthy();
  expect(screen.queryByRole("checkbox",{name:"附上游標前文"})).toBeNull();
});
it.each([
  [{...gemini,...intent,has_key:false}, false],
  [{...gemini,...intent,has_key:true,local_only:false,cloud_consent_valid:true}, true],
  [{provider:"apple",polish_mode:"clean",apple_status:0}, false],
])("reports actual AI readiness without requiring a test in this session", async (patch, ready) => {
  mockSettings(patch as Partial<LlmConfig>); renderAi();
  await waitFor(() => expect((aiSwitch() as HTMLInputElement).checked).toBe(true));
  await waitFor(() => expect(screen.queryByText(/^還差：/) === null).toBe(ready));
});
it.each([
 ["auth", "金鑰無效，請更換後再試。"], ["model_not_found", "模型不存在，請更換服務或模型。"],
 ["bad_request", "請求格式不相容，請確認模型與服務設定。"], ["rate_limited", "請求太頻繁，稍後再試。"],
 ["server", "服務暫時故障，請稍後再試。"], ["timeout", "連線逾時，請稍後再試。"],
 ["connect", "連不上服務，請確認網路與服務網址。"], ["invalid_response", "服務回應格式不正確，已保留原文。"],
 ["missing_key", "沒有金鑰，請先儲存金鑰。"], ["cancelled", "AI 整理已取消。"],
])("shows the backend copy for diagnostic code %s", async (code, message) => {
 mockSettings({...gemini,...intent,has_key:true,local_only:false,cloud_consent_valid:true},{code,message}); renderAi();
 fireEvent.click(await screen.findByRole("button",{name:"測試連線"}));
 expect(await screen.findByRole("alert")).toHaveProperty("textContent",`連線失敗：${message}`);
});

it("requires confirmation to remove the AI key, permits cancel, and keeps service settings", async () => {
  const llm = mockSettings({...gemini,...intent,has_key:true}); renderAi();
  // 移除收在「更換」裡，平常只露出測試連線與更換。
  fireEvent.click(await screen.findByRole("button", {name:"更換"}));
  fireEvent.click(screen.getByRole("button", {name:"移除"}));
  expect(screen.getByRole("alertdialog", {name:"確認移除 AI 整理金鑰"})).toBeTruthy();
  expect(invoke).not.toHaveBeenCalledWith("set_llm_key",{key:""});
  fireEvent.click(within(screen.getByRole("alertdialog")).getByRole("button",{name:"取消"}));
  expect(screen.queryByRole("alertdialog")).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"移除"})); fireEvent.click(within(screen.getByRole("alertdialog",{name:"確認移除 AI 整理金鑰"})).getByRole("button",{name:"移除"}));
  await waitFor(() => expect(llm.has_key).toBe(false));
  expect(llm.base_url).toBe(gemini.base_url); expect(llm.polish_mode).toBe("intent");
});
it.each([["ollama","Ollama"],["lmstudio","LM Studio"],["builtin","ShuoType 內建模型"],["codex","Codex"]])("preserves legacy %s on opening and only changes it after explicit selection", async (provider,name) => {
  const llm=mockSettings({provider,polish_mode:provider === "codex" ? "correct" : "clean"}); renderAi();
  const option=await screen.findByRole("option",{name:`目前：${name}`}); expect((option as HTMLOptionElement).disabled).toBe(true);
  expect(invoke.mock.calls.some(([cmd]) => ["set_llm_config","set_polish_mode","set_local_only","get_codex_status","list_builtin_llms","list_provider_models"].includes(cmd))).toBe(false);
  expect(screen.getByText(/目前使用舊版 AI 整理/)).toBeTruthy();
  fireEvent.change(screen.getByLabelText("AI 整理服務"),{target:{value:"gemini"}});
  await waitFor(() => expect(llm.provider).toBe("custom"));
});
it("switches a downloaded model immediately while selecting an undownloaded model never downloads", async () => {
  mockSettings(); const original=invoke.getMockImplementation()!;
  invoke.mockImplementation((cmd,args) => cmd === "list_models" ? Promise.resolve([
    {id:"tiny",label:"Tiny",size_mb:75,available:true,downloaded:false,active:true,downloading:false},
    {id:"small",label:"Small",size_mb:465,available:true,downloaded:true,active:false,downloading:false},
    {id:"large",label:"Large",size_mb:2951,available:true,downloaded:false,recommended:true,active:false,downloading:false},
    {id:"preview",label:"Preview",available:false,preview:true,downloaded:false},
  ]) : original(cmd,args)); renderAi();
  const menu=await screen.findByRole("combobox",{name:"語音辨識模型"});
  await screen.findByRole("option",{name:/Small/});
  expect(screen.queryByRole("option",{name:/Preview/})).toBeNull();
  fireEvent.change(menu,{target:{value:"large"}}); expect(invoke).not.toHaveBeenCalledWith("download_model",expect.anything()); expect(invoke).not.toHaveBeenCalledWith("set_model",expect.anything());
  fireEvent.change(menu,{target:{value:"small"}}); await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_model",{id:"small"}));
});
it("requests activation with the settings download and offers 使用 when it is downloaded but not active", async () => {
  mockSettings(); const original=invoke.getMockImplementation()!;
  let largeDownloaded=false;
  invoke.mockImplementation((cmd,args) => cmd === "list_models" ? Promise.resolve([
    {id:"tiny",label:"Tiny",size_mb:75,available:true,downloaded:true,active:true,downloading:false},
    {id:"large",label:"Large",size_mb:2951,available:true,downloaded:largeDownloaded,active:false,downloading:false},
  ]) : original(cmd,args)); renderAi();
  const menu=await screen.findByRole("combobox",{name:"語音辨識模型"});
  await screen.findByRole("option",{name:/Large/});
  fireEvent.change(menu,{target:{value:"large"}});
  largeDownloaded=true;
  fireEvent.click(await screen.findByRole("button",{name:"下載"}));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("download_model",{id:"large",activate:true}));
  fireEvent.click(await screen.findByRole("button",{name:"使用"}));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_model",{id:"large"}));
});
it("saves custom endpoint and model in order without enabling transmission or testing", async () => {
  const llm=mockSettings({provider:"custom",base_url:"https://custom.example/v1",model:"old",...intent}); renderAi();
  const url=await screen.findByLabelText("AI 整理服務網址");
  fireEvent.change(url,{target:{value:"https://new.example/v1"}});
  fireEvent.change(screen.getByLabelText("AI 整理模型"),{target:{value:"new"}});
  await waitFor(() => expect(llm.model).toBe("new")); expect(llm.base_url).toBe("https://new.example/v1");
  expect(llm.local_only).toBe(true); expect(invoke).not.toHaveBeenCalledWith("test_polish");
});

it("only replaces a legacy mode after toggling AI off and confirming the new behavior", async () => {
  const llm=mockSettings({...gemini,polish_mode:"organize",organize_consent_valid:true}); renderAi();
  await screen.findByText(/目前使用舊版 AI 整理/); expect(llm.polish_mode).toBe("organize");
  fireEvent.click(aiSwitch()); await waitFor(() => expect(llm.polish_mode).toBe("raw"));
  fireEvent.click(aiSwitch()); expect(screen.getByText("開啟「AI 整理」？")).toBeTruthy(); expect(llm.polish_mode).toBe("raw");
  fireEvent.click(screen.getByRole("button",{name:"開啟 AI 整理"})); await waitFor(() => expect(llm.polish_mode).toBe("intent"));
  expect(llm.cloud_consent_valid).toBe(true);
});
it("upgrades a legacy mode with one button but still requires the intent consent panel", async () => {
  const llm=mockSettings({...gemini,polish_mode:"organize",organize_consent_valid:true,local_only:false,cloud_consent_valid:true}); renderAi();
  await screen.findByText(/目前使用舊版 AI 整理/); expect(llm.polish_mode).toBe("organize");
  fireEvent.click(screen.getByRole("button",{name:"改用新版"}));
  expect(await screen.findByText("開啟「AI 整理」？")).toBeTruthy();
  expect(llm.polish_mode).toBe("raw"); expect(llm.local_only).toBe(true);
  expect(invoke).not.toHaveBeenCalledWith("set_polish_mode",expect.objectContaining({mode:"intent"}));
  expect(screen.queryByRole("button",{name:"改用新版"})).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"開啟 AI 整理"}));
  await waitFor(() => expect(llm.polish_mode).toBe("intent"));
  expect(invoke).toHaveBeenCalledWith("set_polish_mode",{mode:"intent",confirmed:true});
  expect(llm.local_only).toBe(false);
});
it("upgrading a cloud legacy mode re-confirms the transfer even with intent consent, and stays put on failure", async () => {
  const llm=mockSettings({...gemini,polish_mode:"organize",organize_consent_valid:true,intent_consent_valid:true}); renderAi();
  const original=invoke.getMockImplementation()!;
  let fail=true; invoke.mockImplementation((cmd,args) => cmd === "set_local_only" && fail ? Promise.reject(Error("寫入失敗 fixture")) : original(cmd,args));
  fireEvent.click(await screen.findByRole("button",{name:"改用新版"}));
  await screen.findByRole("alert"); expect(llm.polish_mode).toBe("organize");
  expect(screen.queryByText("開啟「AI 整理」？")).toBeNull();
  fail=false; fireEvent.click(await screen.findByRole("button",{name:"改用新版"}));
  // 改用新版會先關閉（收回傳送同意），所以雲端服務要再按一次確認。
  expect(await screen.findByText("開啟「AI 整理」？")).toBeTruthy(); expect(llm.polish_mode).toBe("raw");
  fireEvent.click(confirmButton("開啟 AI 整理"));
  await waitFor(() => expect(llm.polish_mode).toBe("intent"));
  expect(llm.cloud_consent_valid).toBe(true);
  expect(screen.queryByText("開啟「AI 整理」？")).toBeNull();
});
it("keeps the local download cancellable and returns to retry after a failed start", async () => {
  mockSettings(); const original=invoke.getMockImplementation()!;
  let fail=true; invoke.mockImplementation((cmd,args) => cmd === "download_model" && fail ? Promise.reject(Error("下載失敗 fixture")) : original(cmd,args)); renderAi();
  fireEvent.click(await screen.findByRole("button",{name:"下載"})); await screen.findByRole("alert");
  expect((screen.getByRole("button",{name:"下載"}) as HTMLButtonElement).disabled).toBe(false);
  fail=false; fireEvent.click(screen.getByRole("button",{name:"下載"}));
  fireEvent.click(await screen.findByRole("button",{name:"取消 Tiny下載"}));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("cancel_download")); expect(screen.getByText("取消中…")).toBeTruthy();
});


it.each([gemini.base_url, "https://api.openai.com/v1"])("keeps custom model editable after typing preset URL %s", async (url) => {
  const llm = mockSettings({...gemini, ...intent}); renderAi();
  await screen.findByLabelText("AI 整理服務");
  fireEvent.change(screen.getByLabelText("AI 整理服務"), {target:{value:"custom"}});
  await waitFor(() => expect(llm.base_url).toBe(""));
  fireEvent.change(screen.getByLabelText("AI 整理服務網址"), {target:{value:url}});
  await waitFor(() => expect(llm.base_url).toBe(url));
  expect((screen.getByLabelText("AI 整理服務") as HTMLSelectElement).value).toBe("custom");
  fireEvent.change(screen.getByLabelText("AI 整理模型"), {target:{value:"my-model"}});
  await waitFor(() => expect(llm.model).toBe("my-model"));
});

it("allows testing an anonymous loopback custom service", async () => {
  mockSettings({provider:"custom", base_url:"http://localhost:1234/v1", model:"local-model", ...intent});
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation(async (cmd, args) => {
    const result = await original(cmd, args);
    return cmd === "get_llm_config" ? {...result, execution_location:"local_service", blocked_reason:null, effective_mode:"intent"} : result;
  });
  renderAi();
  const button = await screen.findByRole("button", {name:"測試連線"});
  expect(screen.queryByText("還差：貼上金鑰")).toBeNull();
  expect((button as HTMLButtonElement).disabled).toBe(false);
  fireEvent.click(button);
  expect(await screen.findByText("✓ 禮拜四見。", {selector:"span"})).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("test_polish");
});

it("keeps an incomplete custom preset URL editable when reopening settings", async () => {
  mockSettings({...gemini, ...intent, model:""}); renderAi();
  await screen.findByLabelText("AI 整理服務");
  expect((screen.getByLabelText("AI 整理模型") as HTMLSelectElement).value).toBe("__custom");
  expect((screen.getByLabelText("自訂模型名稱") as HTMLInputElement).value).toBe("");
});

it("offers known models in a menu and shows a text field only after choosing 自訂…", async () => {
  const llm = mockSettings({...gemini, ...intent}); renderAi();
  await screen.findByLabelText("AI 整理服務");
  const model = screen.getByRole("combobox",{name:"AI 整理模型"}) as HTMLSelectElement;
  expect(model.value).toBe("gemini-3.5-flash-lite");
  expect([...model.options].map((option) => option.textContent)).toEqual(["Gemini 3.5 Flash-Lite","自訂…"]);
  expect(screen.queryByLabelText("自訂模型名稱")).toBeNull();
  fireEvent.change(model, {target:{value:"__custom"}});
  expect(invoke).not.toHaveBeenCalledWith("set_llm_config", expect.anything());
  fireEvent.change(screen.getByLabelText("自訂模型名稱"), {target:{value:"another-model"}});
  await waitFor(() => expect(llm.model).toBe("another-model"));
  expect((screen.getByRole("combobox",{name:"AI 整理模型"}) as HTMLSelectElement).value).toBe("__custom");
  fireEvent.change(screen.getByRole("combobox",{name:"AI 整理模型"}), {target:{value:"gemini-3.5-flash-lite"}});
  await waitFor(() => expect(llm.model).toBe("gemini-3.5-flash-lite"));
  expect(screen.queryByLabelText("自訂模型名稱")).toBeNull();
});
it("puts 測試連線 in the saved-key row and drops captions that only repeat the label", async () => {
  mockSettings({...gemini,...intent,has_key:true,local_only:false,cloud_consent_valid:true}); renderAi();
  const test = await screen.findByRole("button",{name:"測試連線"});
  expect(test.closest(".row")?.querySelector(".row-label")?.textContent).toBe("金鑰");
  expect(screen.getAllByRole("button",{name:"測試連線"})).toHaveLength(1);
  expect(screen.queryByText("用哪個 AI 整理文字。")).toBeNull();
  expect(screen.queryByText("服務提供的模型名稱。")).toBeNull();
  expect(screen.queryByText("確認設定後，送一句範例文字測試。")).toBeNull();
  await waitFor(() => expect((test as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(test);
  expect(await screen.findByText("✓ 禮拜四見。")).toBeTruthy();
});

it("focuses the AI switch after async settings load and shows the task explanation at the top", async () => {
  mockSettings();
  const handled = vi.fn();
  render(<Settings initialSection="ai" textSize={100} onTextSizeChange={vi.fn()} status={status} mic={{level:0,active:false} as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget="ai" onFocusTargetHandled={handled} navigationNotice="翻譯需要先開啟 AI 整理。" />);
  await waitFor(() => expect(document.activeElement).toBe(aiSwitch()));
  expect(handled).toHaveBeenCalledTimes(1);
  expect(screen.getByText("翻譯需要先開啟 AI 整理。")).toBeTruthy();
});
it("describes the history switch the same way retention actually behaves", async () => {
  mockSettings();
  render(<Settings initialSection="privacy" textSize={100} onTextSizeChange={vi.fn()} status={status} mic={{level:0,active:false} as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
  expect(await screen.findByText("關閉後，新聽寫不會保存到這台 Mac；既有紀錄仍依保留期限清除。")).toBeTruthy();
  expect(screen.queryByText(/直到你在歷史頁清除/)).toBeNull();
});

it.each([
  [undefined, "使用中", null],
  ["gemini", "作為備用", /雲端服務都失敗時才會用/],
])("labels the local model honestly when the first service is %s", async (provider, activeLabel, sub) => {
  mockSettings(); const original=invoke.getMockImplementation()!;
  invoke.mockImplementation((cmd,args) => cmd === "list_models" ? Promise.resolve([
    {id:"tiny",label:"Tiny",size_mb:75,available:true,downloaded:true,active:true,downloading:false},
    {id:"small",label:"Small",size_mb:465,available:true,downloaded:true,active:false,downloading:false},
  ]) : original(cmd,args));
  render(<Settings initialSection="ai" textSize={100} onTextSizeChange={vi.fn()} status={{...status, model_present:true, stt_provider:provider} as Status} mic={{level:0,active:false} as MicLevel} progress={null} onDownloadStart={vi.fn()} refresh={vi.fn()} onToast={vi.fn()} onOpenSetup={vi.fn()} focusTarget={null} onFocusTargetHandled={vi.fn()} />);
  const controls = (await screen.findByRole("combobox",{name:"語音辨識模型"})).closest(".model-row-controls") as HTMLElement;
  await waitFor(() => expect(within(controls).getByRole("status").textContent).toBe(activeLabel));
  // 已下載、自己就是第一順位時不另外寫說明（標題列已寫在這台 Mac 處理）。
  if (sub) expect(screen.getByText(sub)).toBeTruthy(); else expect(screen.queryByText(/音訊留在這台 Mac/)).toBeNull();
  fireEvent.change(screen.getByRole("combobox",{name:"語音辨識模型"}),{target:{value:"small"}});
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_model",{id:"small"}));
});

it("Gemini 整理與語音辨識共用金鑰：不再要求貼第二次，移除時說明兩邊都受影響", async () => {
  mockSettings({...gemini,...intent,has_key:true,shared_key_service:"gemini",local_only:false,cloud_consent_valid:true}); renderAi();
  await waitFor(() => expect(screen.getByText("與語音辨識共用同一把金鑰。")).toBeTruthy());
  expect(screen.queryByLabelText("AI 整理金鑰")).toBeNull();
  fireEvent.click(screen.getByRole("button",{name:"更換"}));
  fireEvent.click(screen.getByRole("button",{name:"移除"}));
  expect(screen.getByText("移除後，AI 整理和語音辨識的 Google Gemini 都要重新提供金鑰。")).toBeTruthy();
});

it("a speech-service change waits for pending AI setting saves before reloading, so typed values are not reverted", async () => {
  const llm = mockSettings({provider:"custom",base_url:"https://old.example/v1",model:"m",...intent,local_only:false,cloud_consent_valid:true});
  const base = invoke.getMockImplementation()!;
  let release: () => void = () => {};
  invoke.mockImplementation(async (cmd, args = {}) => {
    if (cmd === "set_llm_config") { await new Promise<void>((resolve) => { release = resolve; }); }
    return base(cmd, args);
  });
  renderAi();
  const url = await screen.findByLabelText("AI 整理服務網址") as HTMLInputElement;
  fireEvent.change(url, {target:{value:"https://new.example/v1"}});
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_llm_config", expect.objectContaining({baseUrl:"https://new.example/v1"})));
  const reads = invoke.mock.calls.filter(([cmd]) => cmd === "get_llm_config").length;
  window.dispatchEvent(new Event("stt-services-changed"));
  await new Promise((resolve) => setTimeout(resolve, 20));
  // 寫入還沒完成：不讀舊值，欄位維持使用者剛輸入的網址。
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "get_llm_config").length).toBe(reads);
  expect(url.value).toBe("https://new.example/v1");
  release();
  await waitFor(() => expect(invoke.mock.calls.filter(([cmd]) => cmd === "get_llm_config").length).toBeGreaterThan(reads));
  expect(llm.base_url).toBe("https://new.example/v1");
  expect((screen.getByLabelText("AI 整理服務網址") as HTMLInputElement).value).toBe("https://new.example/v1");
});
