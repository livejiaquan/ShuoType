import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import Dictionary from "./Dictionary";

const { invoke, listeners } = vi.hoisted(() => ({ invoke: vi.fn(), listeners: new Map<string, (event: { payload: unknown }) => void>() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async (name: string, handler: (event: { payload: unknown }) => void) => { listeners.set(name, handler); return () => listeners.delete(name); }) }));
let terms: string[];
let rules: { from: string; to: string }[];
let learning: { enabled: boolean; terms: { from: string; term: string; active: boolean; dismissed: boolean; observations: number }[] };
beforeEach(() => {
  terms = ["Manual"];
  rules = [{ from: "Cloude", to: "Claude" }];
  learning = { enabled: false, terms: [
    { from: "tow ree", term: "Tauri", active: true, dismissed: false, observations: 2 },
    { from: "code x", term: "Codex", active: false, dismissed: false, observations: 1 },
    { from: "hidden", term: "Ignored", active: false, dismissed: true, observations: 1 },
  ] };
  invoke.mockImplementation(async (command, args) => {
    if (command === "get_vocabulary") return terms;
    if (command === "get_dictionary") return rules;
    if (command === "get_edit_learning") return learning;
    if (command === "set_vocabulary") terms = args.terms;
    if (command === "set_dictionary") rules = args.entries;
    if (command === "manage_learned_term") { learning = { ...learning, terms: learning.terms.map((term) => term.term === args.term ? { ...term, active: args.action === "accept", dismissed: args.action === "dismiss" } : term) }; return learning; }
    return null;
  });
});
afterEach(() => { cleanup(); invoke.mockReset(); vi.restoreAllMocks(); });
async function open() { render(<Dictionary onOpenLearning={vi.fn()} />); await screen.findByText("Manual"); }
const row = (label: string) => screen.getAllByRole("article", { name: label })[0];
/** 每格只有一個 ⋯：打開它再按選單裡的項目。 */
function menuAction(label: string, action: string) {
  const cell = row(label);
  fireEvent.click(within(cell).getByRole("button", { name: `「${label}」的選項` }));
  fireEvent.click(within(cell).getByRole("button", { name: action }));
}
/** 單筆移除要確認。 */
async function removeWord(label: string, action = "移除…") {
  menuAction(label, action);
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "移除" }));
}

it("filters manual/automatic entries, hides dismissed terms, and expands search", async () => {
  await open();
  expect(screen.queryByText("Ignored")).toBeNull();
  expect(row("Cloude → Claude")).toBeTruthy();
  expect(screen.queryByRole("textbox")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "自動新增" }));
  expect(screen.queryByText("Manual")).toBeNull();
  expect(screen.getByText("Codex")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "手動新增" }));
  expect(screen.queryByText("Codex")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "搜尋字典" }));
  fireEvent.change(screen.getByRole("textbox", { name: "搜尋詞" }), { target: { value: "Cloude" } });
  expect(screen.queryByText("Manual")).toBeNull();
  expect(row("Cloude → Claude")).toBeTruthy();
});
it("adds a vocabulary term and restores the opener on close", async () => {
  await open(); const opener = screen.getByRole("button", { name: "新增詞…" }); opener.focus(); fireEvent.click(opener);
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByText("會當作提示，送給有開啟字典詞彙的雲端辨識服務。")).toBeTruthy();
  fireEvent.change(within(dialog).getByLabelText("詞"), { target: { value: "OpenSlide" } });
  fireEvent.submit(within(dialog).getByRole("button", { name: "儲存" }).closest("form")!);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("set_vocabulary", { terms: ["Manual", "OpenSlide"] });
  expect(screen.getByText("OpenSlide")).toBeTruthy(); expect(document.activeElement).toBe(opener);
});
it("adds and edits fixed replacements atomically", async () => {
  await open(); fireEvent.click(screen.getByRole("button", { name: "新增詞…" }));
  fireEvent.change(screen.getByLabelText("詞"), { target: { value: "ShuoType" } });
  fireEvent.click(screen.getByLabelText("常被聽錯，要自動改正"));
  // 勾選後欄位變成「常被聽成／應該是」，剛輸入的詞留在「應該是」。
  expect(document.activeElement).toBe(screen.getByLabelText("常被聽成"));
  expect((screen.getByLabelText("應該是") as HTMLInputElement).value).toBe("ShuoType");
  fireEvent.change(screen.getByLabelText("常被聽成"), { target: { value: "克拉洛" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await screen.findByRole("article", { name: "克拉洛 → ShuoType" });
  expect(invoke).toHaveBeenCalledWith("set_dictionary", { entries: [{ from: "Cloude", to: "Claude" }, { from: "克拉洛", to: "ShuoType" }] });
  menuAction("克拉洛 → ShuoType", "編輯…");
  expect(within(screen.getByRole("dialog")).getByText("編輯詞")).toBeTruthy();
  expect(screen.queryByLabelText("常被聽錯，要自動改正")).toBeNull();
  fireEvent.change(screen.getByLabelText("常被聽成"), { target: { value: "克拉羅" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await screen.findByRole("article", { name: "克拉羅 → ShuoType" }); expect(screen.queryByRole("article", { name: "克拉洛 → ShuoType" })).toBeNull();
});
it("saves a plain word when the auto-correct box is unchecked again", async () => {
  await open(); fireEvent.click(screen.getByRole("button", { name: "新增詞…" }));
  fireEvent.click(screen.getByLabelText("常被聽錯，要自動改正"));
  fireEvent.change(screen.getByLabelText("常被聽成"), { target: { value: "open slide" } });
  fireEvent.change(screen.getByLabelText("應該是"), { target: { value: "OpenSlide" } });
  fireEvent.click(screen.getByLabelText("常被聽錯，要自動改正"));
  expect((screen.getByLabelText("詞") as HTMLInputElement).value).toBe("OpenSlide");
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await screen.findByText("OpenSlide");
  expect(writes()).toEqual([["set_vocabulary", { terms: ["Manual", "OpenSlide"] }]]);
});
it("shows the misheard form muted before an arrow so replacements differ from plain words", async () => {
  await open();
  const replacement = row("Cloude → Claude");
  expect(replacement.querySelector(".dictionary-from")?.textContent).toBe("Cloude");
  expect(row("Manual").querySelector(".dictionary-from")).toBeNull();
  // 手動加的詞沒有圖示；只有自動學到的詞有 ✦。
  expect(row("Manual").querySelector("svg")).toBeNull();
  expect(row("Tauri").querySelector(".learned-icon")).toBeTruthy();
});
it("removes vocabulary and fixed replacements through their existing commands after confirmation", async () => {
  await open(); await removeWord("Manual");
  await waitFor(() => expect(screen.queryByText("Manual")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("set_vocabulary", { terms: [] });
  await removeWord("Cloude → Claude");
  await waitFor(() => expect(screen.queryByRole("article", { name: "Cloude → Claude" })).toBeNull());
  expect(invoke).toHaveBeenCalledWith("set_dictionary", { entries: [] });
});
it.each(["取消", "Esc"])("asks before removing a single word and %s keeps it", async (action) => {
  await open(); menuAction("Manual", "移除…");
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByText("移除「Manual」？")).toBeTruthy();
  expect(within(dialog).getByText("這個詞會從字典移除，無法復原。")).toBeTruthy();
  if (action === "Esc") fireEvent(dialog, new Event("cancel", { cancelable: true }));
  else fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
  expect(screen.queryByRole("dialog")).toBeNull(); expect(writes()).toEqual([]);
  expect(document.activeElement).toBe(within(row("Manual")).getByRole("button", { name: "「Manual」的選項" }));
});
it("says a learned word will not be learned again when removing it", async () => {
  await open(); menuAction("Tauri", "移除並不再學習…");
  const dialog = screen.getByRole("dialog");
  expect(within(dialog).getByText("移除並不再學習「Tauri」？")).toBeTruthy();
  expect(within(dialog).getByText("之後聽寫時不會再自動加入這個詞。")).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "移除" }));
  await screen.findByText("已移除「Tauri」，之後不會再學。");
  expect(writes()).toEqual([["manage_learned_term", { term: "Tauri", action: "dismiss" }]]);
});
it("keeps one ⋯ per word whose menu closes with Esc or a click outside", async () => {
  await open();
  for (const cell of screen.getAllByRole("article")) expect(within(cell).getAllByRole("button")).toHaveLength(1);
  const trigger = within(row("Manual")).getByRole("button", { name: "「Manual」的選項" });
  fireEvent.click(trigger); expect(trigger.getAttribute("aria-expanded")).toBe("true");
  fireEvent.keyDown(within(row("Manual")).getByRole("button", { name: "選取" }), { key: "Escape" });
  expect(within(row("Manual")).queryByRole("button", { name: "選取" })).toBeNull(); expect(document.activeElement).toBe(trigger);
  fireEvent.click(trigger); fireEvent.pointerDown(document.body);
  expect(within(row("Manual")).queryByRole("button", { name: "選取" })).toBeNull();
  expect(screen.queryByText(/已選擇/)).toBeNull();
});
it("accepts candidates and ignores learned terms without duplicating manual vocabulary", async () => {
  await open(); expect(screen.getByText("待確認")).toBeTruthy();
  menuAction("Codex", "採用");
  await waitFor(() => expect(screen.queryByText("待確認")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("manage_learned_term", { term: "Codex", action: "accept" });
  await removeWord("Codex", "移除並不再學習…");
  await waitFor(() => expect(screen.queryByText("Codex")).toBeNull());
  expect(invoke).toHaveBeenCalledWith("manage_learned_term", { term: "Codex", action: "dismiss" });
});
it("dismisses a pending candidate", async () => {
  await open(); menuAction("Codex", "略過");
  await waitFor(() => expect(screen.queryByText("Codex")).toBeNull());
  expect(writes()).toEqual([["manage_learned_term", { term: "Codex", action: "dismiss" }]]);
});
it("shows empty state and the learning settings link only under automatic filter", async () => {
  terms = []; rules = []; learning.terms = [];
  const onOpenLearning = vi.fn(); render(<Dictionary onOpenLearning={onOpenLearning} />);
  await screen.findByText("字典還沒有詞"); expect(screen.queryByText("前往設定")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "自動新增" }));
  expect(screen.getByText("還沒有自動學到的詞")).toBeTruthy();
  fireEvent.click(screen.getByText("前往設定"));
  expect(onOpenLearning).toHaveBeenCalledOnce();
});
it("puts 新增詞 in the middle of an empty dictionary instead of the header", async () => {
  terms = []; rules = []; learning.terms = [];
  render(<Dictionary onOpenLearning={vi.fn()} />); await screen.findByText("字典還沒有詞");
  const add = screen.getAllByRole("button", { name: "新增詞…" });
  expect(add).toHaveLength(1); expect(add[0].closest(".phase-b-empty")).toBeTruthy();
  expect(add[0].className).toBe("btn-primary");
  expect(screen.queryByRole("button", { name: "匯入…" })).toBeNull();
  fireEvent.click(add[0]);
  fireEvent.change(screen.getByLabelText("詞"), { target: { value: "First" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await screen.findByText("First");
  expect(screen.getByRole("button", { name: "新增詞…" }).closest("header")).toBeTruthy();
});
it("tells the automatic filter apart from an empty dictionary", async () => {
  learning = { enabled: true, terms: [] };
  await open(); fireEvent.click(screen.getByRole("button", { name: "自動新增" }));
  expect(screen.getByText("還沒有自動學到的詞")).toBeTruthy();
  expect(screen.queryByText("字典還沒有詞")).toBeNull();
  expect(screen.getByText("你在聽寫後改過的短詞，會出現在這裡。")).toBeTruthy();
});
it("keeps the dialog and draft when saving fails and allows retry", async () => {
  await open(); const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "set_vocabulary" ? Promise.reject("fixture write failure") : original(command, args));
  fireEvent.click(screen.getByRole("button", { name: "新增詞…" }));
  fireEvent.change(screen.getByLabelText("詞"), { target: { value: "Retry" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  expect((await screen.findByRole("alert")).textContent).toBe("變更未能儲存，請再試一次。");
  expect((screen.getByLabelText("詞") as HTMLInputElement).value).toBe("Retry");
  invoke.mockImplementation(original); fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await screen.findByText("Retry"); expect(screen.queryByRole("dialog")).toBeNull();
});
it("says the vocabulary is full instead of asking to retry, and never calls the backend", async () => {
  terms = Array.from({ length: 1000 }, (_, index) => `詞${index}`);
  // 一千個詞渲染較慢，機器忙時放寬等待時間。
  render(<Dictionary onOpenLearning={vi.fn()} />); await screen.findByText("詞0", undefined, { timeout: 5000 });
  invoke.mockClear();
  fireEvent.click(screen.getByRole("button", { name: "新增詞…" }));
  fireEvent.change(screen.getByLabelText("詞"), { target: { value: "多一個" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  expect((await screen.findByRole("alert", undefined, { timeout: 5000 })).textContent).toBe("詞彙已達 1,000 個上限，請先移除不用的詞再新增。");
  expect(invoke).not.toHaveBeenCalledWith("set_vocabulary", expect.anything());
}, 20_000);
it("maps the backend vocabulary_limit code to the full message instead of asking to retry", async () => {
  await open(); const original = invoke.getMockImplementation()!;
  // 後端用 code 分類；訊息文字改寫也不影響判斷。
  invoke.mockImplementation((command, args) => command === "set_vocabulary" ? Promise.reject({ code: "vocabulary_limit", message: "任何文字" }) : original(command, args));
  fireEvent.click(screen.getByRole("button", { name: "新增詞…" }));
  fireEvent.change(screen.getByLabelText("詞"), { target: { value: "多一個" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  expect((await screen.findByRole("alert")).textContent).toBe("詞彙已達 1,000 個上限，請先移除不用的詞再新增。");
}, 20_000);
it("shows backend validation messages and clears a save error when the dialog closes", async () => {
  await open(); const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "set_dictionary" ? Promise.reject({ code: "rule_conflict", message: "同一個「常被聽成」有兩個不同的「應該是」，請只留一個再儲存。" }) : original(command, args));
  menuAction("Cloude → Claude", "編輯…");
  fireEvent.change(screen.getByLabelText("應該是"), { target: { value: "Claude AI" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  expect((await screen.findByRole("alert")).textContent).toBe("同一個「常被聽成」有兩個不同的「應該是」，請只留一個再儲存。");
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(screen.queryByRole("alert")).toBeNull();
});
it("offers 重試 only for load failures, and a successful reload clears the error", async () => {
  const original = invoke.getMockImplementation()!;
  let fail = true;
  invoke.mockImplementation((command, args) => command === "get_vocabulary" && fail ? Promise.reject("io") : original(command, args));
  render(<Dictionary onOpenLearning={vi.fn()} />);
  expect((await screen.findByRole("alert")).textContent).toContain("無法讀取字典");
  fail = false;
  fireEvent.click(screen.getByRole("button", { name: "重試" }));
  await screen.findByText("Manual");
  expect(screen.queryByRole("alert")).toBeNull();
  // 儲存失敗沒有「重試」（重新讀取不會讓儲存成功）。
  invoke.mockImplementation((command, args) => command === "set_vocabulary" ? Promise.reject("io") : original(command, args));
  await removeWord("Manual");
  expect((await screen.findByRole("alert")).textContent).toBe("變更未能儲存，請再試一次。");
  expect(screen.queryByRole("button", { name: "重試" })).toBeNull();
  invoke.mockImplementation(original);
  await removeWord("Manual");
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});
it("Esc cancels without saving", async () => {
  await open(); fireEvent.click(screen.getByRole("button", { name: "新增詞…" }));
  fireEvent(screen.getByRole("dialog"), new Event("cancel", { cancelable: true }));
  expect(screen.queryByRole("dialog")).toBeNull(); expect(invoke).not.toHaveBeenCalledWith("set_vocabulary", expect.anything());
});

async function chooseFile(text: string, name = "words.csv", type = "text/csv", read = () => Promise.resolve(text)) {
  const input = screen.getByLabelText("匯入字典檔案") as HTMLInputElement;
  const file = new File([text], name, { type });
  Object.defineProperty(file, "text", { value: read });
  fireEvent.change(input, { target: { files: [file] } });
}
/** 匯入移到頁面上：選好檔案才出現預覽對話框。 */
async function importFile(...args: Parameters<typeof chooseFile>) {
  await chooseFile(...args);
  return screen.findByRole("dialog");
}
const writes = () => invoke.mock.calls.filter(([command]) => command === "set_vocabulary" || command === "set_dictionary" || command === "manage_learned_term");

it("treats adopted learned terms as duplicates but still allows importing a pending candidate", async () => {
  await open(); const dialog = await importFile("Tauri\nCodex");
  await within(dialog).findByText("將新增 1 個詞、0 組自動改正");
  fireEvent.click(within(dialog).getByText("略過 1 筆"));
  expect(within(dialog).getByText("Tauri — 重複")).toBeTruthy();
});
it("opens the hidden file picker from the page and previews then merges both lists exactly once", async () => {
  await open();
  const input = screen.getByLabelText("匯入字典檔案") as HTMLInputElement;
  expect(input.type).toBe("file"); expect(input.hidden).toBe(true);
  expect(input.accept).toBe(".csv,.txt,text/csv,text/plain");
  const pick = vi.spyOn(input, "click");
  const opener = screen.getByRole("button", { name: "匯入…" });
  expect(opener.closest("header")).toBeTruthy();
  fireEvent.click(opener);
  expect(pick).toHaveBeenCalledOnce();
  const dialog = await importFile("Manual\nOpenSlide\n克拉洛,ShuoType\nCodex\na,b,c");
  await within(dialog).findByText("將新增 2 個詞、1 組自動改正");
  expect(within(dialog).getByText("克拉洛 → ShuoType")).toBeTruthy();
  fireEvent.click(within(dialog).getByText("略過 2 筆"));
  expect(within(dialog).getByText("Manual — 重複")).toBeTruthy();
  expect(within(dialog).getByText("a,b,c — 格式不符")).toBeTruthy();
  expect(writes()).toEqual([]);
  fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  await screen.findByText("已匯入 3 個項目");
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(writes()).toEqual([
    ["set_vocabulary", { terms: ["Manual", "OpenSlide", "Codex"] }],
    ["set_dictionary", { entries: [{ from: "Cloude", to: "Claude" }, { from: "克拉洛", to: "ShuoType" }] }],
  ]);
  expect(screen.getByText("OpenSlide")).toBeTruthy();
});
it.each(["取消", "Esc"])("cancels an import using %s without writes", async (action) => {
  await open(); const dialog = await importFile("OpenSlide");
  await within(dialog).findByText("將新增 1 個詞、0 組自動改正");
  if (action === "Esc") fireEvent(dialog, new Event("cancel", { cancelable: true }));
  else fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
  expect(screen.queryByRole("dialog")).toBeNull(); expect(writes()).toEqual([]);
});
it("disables importing when every row is skipped", async () => {
  await open(); const dialog = await importFile("Manual\na,b,c");
  await within(dialog).findByText("沒有可新增的項目");
  expect((within(dialog).getByRole("button", { name: "匯入" }) as HTMLButtonElement).disabled).toBe(true);
  expect(writes()).toEqual([]);
});
it("previews only the first ten accepted entries and truncates skipped lines to forty characters", async () => {
  await open(); const long = "字".repeat(201);
  const dialog = await importFile([...Array.from({ length: 12 }, (_, i) => `Word${i}`), long].join("\n"));
  await within(dialog).findByText("將新增 12 個詞、0 組自動改正");
  expect(within(dialog).getByText("Word9")).toBeTruthy();
  expect(within(dialog).queryByText("Word10")).toBeNull();
  fireEvent.click(within(dialog).getByText("略過 1 筆"));
  expect(within(dialog).getByText(`${"字".repeat(40)}… — 太長`)).toBeTruthy();
  expect(within(dialog).queryByText(long)).toBeNull();
});
it("explains and enforces the backend vocabulary total in the preview", async () => {
  terms = Array.from({ length: 1000 }, (_, i) => `Term${i}`);
  render(<Dictionary onOpenLearning={vi.fn()} />); await screen.findByText("Term0");
  // This case verifies the stored total, independent of how many rows are visible.
  fireEvent.click(screen.getByText("自動新增"));
  const dialog = await importFile("Extra\nwrong,right");
  await within(dialog).findByText("將新增 0 個詞、1 組自動改正");
  expect(within(dialog).getByText(/詞彙總數最多 1,000/)).toBeTruthy();
  fireEvent.click(within(dialog).getByText("略過 1 筆")); expect(within(dialog).getByText("Extra — 超過上限")).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  await screen.findByText("已匯入 1 個項目");
  expect(writes()).toEqual([["set_dictionary", { entries: [{ from: "Cloude", to: "Claude" }, { from: "wrong", to: "right" }] }]]);
});
it("keeps the preview on write failure and lets the same file succeed on retry", async () => {
  await open(); const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "set_vocabulary" ? Promise.reject("fixture write failure") : original(command, args));
  const dialog = await importFile("OpenSlide"); await within(dialog).findByText("將新增 1 個詞、0 組自動改正");
  fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  await within(dialog).findByRole("alert"); expect(screen.getByRole("dialog")).toBe(dialog);
  expect(within(dialog).getByText("OpenSlide")).toBeTruthy();
  invoke.mockImplementation(original); fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  await screen.findByText("已匯入 1 個項目"); expect(screen.queryByRole("dialog")).toBeNull();
  expect(writes().every(([command]) => command === "set_vocabulary")).toBe(true);
});
it("retains a successful vocabulary write if the dictionary write fails and retries only remaining items", async () => {
  await open(); const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "set_dictionary" ? Promise.reject("fixture rule failure") : original(command, args));
  const dialog = await importFile("OpenSlide\nwrong,right"); await within(dialog).findByText("將新增 1 個詞、1 組自動改正");
  fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  expect((await within(dialog).findByRole("alert")).textContent).toBe("已匯入 1 個詞；自動改正未能儲存，請再試一次。");
  expect(within(dialog).getByText("將新增 0 個詞、1 組自動改正")).toBeTruthy();
  invoke.mockImplementation(original); fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(writes().filter(([command]) => command === "set_vocabulary")).toHaveLength(1);
  expect(terms).toEqual(["Manual", "OpenSlide"]);
  expect(rules).toEqual([{ from: "Cloude", to: "Claude" }, { from: "wrong", to: "right" }]);
});
it("never admits originally over-limit rows when retrying a partially successful 500-item import", async () => {
  await open(); fireEvent.click(screen.getByText("自動新增"));
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "set_dictionary" ? Promise.reject("fixture rule failure") : original(command, args));
  const dialog = await importFile([...Array.from({ length: 499 }, (_, i) => `Word${i}`), "wrong,right", "Extra"].join("\n"));
  await within(dialog).findByText("將新增 499 個詞、1 組自動改正");
  fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  await within(dialog).findByRole("alert");
  expect(within(dialog).getByText("將新增 0 個詞、1 組自動改正")).toBeTruthy();
  fireEvent.click(within(dialog).getByText("略過 1 筆"));
  expect(within(dialog).getByText("Extra — 超過上限")).toBeTruthy();
  invoke.mockImplementation(original); fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  await waitFor(() => expect(dialog.isConnected).toBe(false));
  expect(writes().filter(([command]) => command === "set_vocabulary")).toHaveLength(1);
  expect(terms).toHaveLength(500); expect(terms).not.toContain("Extra");
});
it.each(["read failure", "image", "binary content"])("shows a file error on the page for %s without saving", async (failure) => {
  await open();
  if (failure === "image") await chooseFile("PNG", "image.png", "image/png");
  else if (failure === "binary content") await chooseFile("binary\u0000data");
  else await chooseFile("", "words.txt", "text/plain", () => Promise.reject(new Error("fixture read failure")));
  expect((await screen.findByRole("alert")).textContent).toBe("無法讀取這個檔案");
  expect(screen.queryByRole("dialog")).toBeNull(); expect(screen.queryByRole("button", { name: "重試" })).toBeNull();
  expect(writes()).toEqual([]);
});
it("shows only the latest file when an earlier read finishes late", async () => {
  await open(); let resolve!: (value: string) => void;
  await chooseFile("", "old.csv", "text/csv", () => new Promise((done) => { resolve = done; }));
  expect((screen.getByRole("button", { name: "讀取中…" }) as HTMLButtonElement).disabled).toBe(true);
  await chooseFile("Fresh", "new.csv");
  const dialog = await screen.findByRole("dialog");
  await act(async () => { resolve("Stale"); });
  expect(within(dialog).getByText("Fresh")).toBeTruthy(); expect(screen.queryByText("Stale")).toBeNull(); expect(writes()).toEqual([]);
});
it("prevents duplicate submits and cancellation while an import write is pending", async () => {
  await open(); const original = invoke.getMockImplementation()!;
  let finish!: () => void;
  invoke.mockImplementation((command, args) => command === "set_vocabulary" ? new Promise<void>((resolve) => { finish = resolve; }) : original(command, args));
  const dialog = await importFile("OpenSlide"); await within(dialog).findByText("將新增 1 個詞、0 組自動改正");
  fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  const saving = within(dialog).getByRole("button", { name: "匯入中…" }) as HTMLButtonElement;
  expect(saving.disabled).toBe(true);
  expect((within(dialog).getByRole("button", { name: "取消" }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(saving); fireEvent(dialog, new Event("cancel", { cancelable: true }));
  expect(screen.getByRole("dialog")).toBe(dialog); expect(writes()).toHaveLength(1);
  finish(); await screen.findByText("已匯入 1 個項目");
});
it("can select the same MIME-less txt file after a read failure", async () => {
  await open();
  await chooseFile("", "words.txt", "", () => Promise.reject(new Error("unreadable")));
  await screen.findByText("無法讀取這個檔案");
  expect((screen.getByLabelText("匯入字典檔案") as HTMLInputElement).value).toBe("");
  const dialog = await importFile("OpenSlide", "words.txt", "");
  await within(dialog).findByText("將新增 1 個詞、0 組自動改正");
  expect(screen.queryByRole("alert")).toBeNull();
  fireEvent.click(within(dialog).getByRole("button", { name: "匯入" }));
  await screen.findByText("已匯入 1 個項目");
  expect(writes()).toEqual([["set_vocabulary", { terms: ["Manual", "OpenSlide"] }]]);
});
it("keeps file import out of the word dialog", async () => {
  await open(); fireEvent.click(screen.getByRole("button", { name: "新增詞…" }));
  expect(within(screen.getByRole("dialog")).queryByRole("button", { name: /匯入/ })).toBeNull();
  expect(writes()).toEqual([]);
});

/** 第一個詞從 ⋯ 選單的「選取」進入選取模式；之後每格左邊有勾選框。 */
function selectWord(label: string) {
  const cell = screen.getAllByRole("article", { name: label })[0];
  const box = within(cell).queryByRole("button", { name: /^選取「/ });
  if (box) fireEvent.click(box);
  else { fireEvent.click(within(cell).getByRole("button", { name: `「${label}」的選項` })); fireEvent.click(within(cell).getByRole("button", { name: "選取" })); }
}
function requestBatchDelete() { const opener = screen.getByRole("button", { name: "移除…" }); opener.focus(); fireEvent.click(opener); return screen.getByRole("dialog"); }

it("lets keyboard users reach each word's ⋯ before hovering", async () => {
  await open(); const trigger = within(row("Manual")).getByRole("button", { name: "「Manual」的選項" });
  trigger.focus(); expect(document.activeElement).toBe(trigger);
});
it("toggles a word by clicking anywhere on it while selecting", async () => {
  await open(); selectWord("Manual");
  fireEvent.click(row("Tauri").querySelector(".dictionary-term")!);
  expect(screen.getByText("已選擇 2 個詞")).toBeTruthy();
});
it("cancels selection with the 取消 button and returns focus to 新增詞", async () => {
  await open(); selectWord("Manual"); selectWord("Tauri");
  fireEvent.click(within(screen.getByRole("group", { name: "字典選擇" })).getByRole("button", { name: "取消" }));
  expect(screen.queryByText(/已選擇/)).toBeNull();
  expect(screen.getByRole("group", { name: "字典來源" })).toBeTruthy();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "新增詞…" }));
  expect(writes()).toEqual([]);
});
it("cancels selection with Esc", async () => {
  await open(); selectWord("Manual");
  fireEvent.keyDown(document.body, { key: "Escape" });
  expect(screen.queryByText(/已選擇/)).toBeNull();
});
it("enters selection from a word's menu, hides row menus and filters, and exits when the last word is unchecked", async () => {
  await open(); selectWord("Manual");
  expect(screen.getByText("已選擇 1 個詞")).toBeTruthy();
  expect(within(row("Manual")).getByRole("button", { name: /^選取「/, pressed: true })).toBeTruthy();
  expect(screen.queryByRole("group", { name: "字典來源" })).toBeNull();
  expect(screen.queryByRole("button", { name: "搜尋字典" })).toBeNull();
  expect(screen.queryByRole("button", { name: "「Manual」的選項" })).toBeNull();
  expect(screen.queryByRole("button", { name: "「Codex」的選項" })).toBeNull();
  selectWord("Tauri"); expect(screen.getByText("已選擇 2 個詞")).toBeTruthy();
  selectWord("Tauri"); selectWord("Manual");
  expect(screen.getByRole("group", { name: "字典來源" })).toBeTruthy();
  expect(screen.queryByText(/已選擇/)).toBeNull(); expect(writes()).toEqual([]);
});
it("leaves ⌘F alone while selecting words, and opens search again afterwards", async () => {
  await open(); selectWord("Manual");
  const blocked = new KeyboardEvent("keydown", { key: "f", metaKey: true, cancelable: true });
  window.dispatchEvent(blocked);
  expect(blocked.defaultPrevented).toBe(false);
  expect(screen.queryByRole("textbox", { name: "搜尋詞" })).toBeNull();
  selectWord("Manual");
  const allowed = new KeyboardEvent("keydown", { key: "f", metaKey: true, cancelable: true });
  act(() => { window.dispatchEvent(allowed); });
  expect(allowed.defaultPrevented).toBe(true);
  expect(screen.getByRole("textbox", { name: "搜尋詞" })).toBeTruthy();
});
it("selects only the current source and search results and clears all selection", async () => {
  await open(); fireEvent.click(screen.getByRole("button", { name: "自動新增" }));
  fireEvent.click(screen.getByRole("button", { name: "搜尋字典" }));
  fireEvent.change(screen.getByRole("textbox", { name: "搜尋詞" }), { target: { value: "tau" } });
  selectWord("Tauri");
  expect(screen.getByRole("button", { name: "取消全選", pressed: true })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "取消全選" }));
  expect((screen.getByRole("textbox", { name: "搜尋詞" }) as HTMLInputElement).value).toBe("tau");
  fireEvent.change(screen.getByRole("textbox", { name: "搜尋詞" }), { target: { value: "" } });
  selectWord("Tauri");
  expect(screen.getByRole("button", { name: "全選" }).getAttribute("aria-checked")).toBe("mixed");
  fireEvent.click(screen.getByRole("button", { name: "全選" }));
  expect(screen.getByText("已選擇 2 個詞")).toBeTruthy();
  const dialog = requestBatchDelete(); fireEvent.click(within(dialog).getByRole("button", { name: "移除" }));
  await screen.findByText("已移除 2 個詞");
  expect(terms).toEqual(["Manual"]); expect(rules).toEqual([{ from: "Cloude", to: "Claude" }]);
  expect(writes()).toEqual([
    ["manage_learned_term", { term: "Tauri", action: "dismiss" }],
    ["manage_learned_term", { term: "Codex", action: "dismiss" }],
  ]);
});
it.each(["取消", "Esc"])("cancels batch deletion with %s without writing or losing selection", async (action) => {
  await open(); selectWord("Manual"); const opener = screen.getByRole("button", { name: "移除…" }); opener.focus();
  const dialog = requestBatchDelete();
  // 只選一個詞時跟單筆移除一樣，直接寫出是哪個詞。
  expect(within(dialog).getByText("移除「Manual」？")).toBeTruthy();
  expect(within(dialog).getByText("這個詞會從字典移除，無法復原。")).toBeTruthy();
  expect(writes()).toEqual([]);
  if (action === "Esc") fireEvent(dialog, new Event("cancel", { cancelable: true }));
  else fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
  expect(screen.queryByRole("dialog")).toBeNull(); expect(writes()).toEqual([]);
  expect(screen.getByText("已選擇 1 個詞")).toBeTruthy(); expect(document.activeElement).toBe(opener);
});
it("batch deletes mixed sources after confirmation using existing commands and dismisses active and pending learned terms", async () => {
  terms.push("Keep"); rules.push({ from: "keep", to: "Keep" });
  await open(); selectWord("Manual"); selectWord("Cloude → Claude"); selectWord("Tauri"); selectWord("Codex");
  const dialog = requestBatchDelete(); expect(within(dialog).getByText("移除 4 個詞？")).toBeTruthy(); expect(writes()).toEqual([]);
  expect(within(dialog).getByText("所選的詞將永久移除，無法恢復；自動學到的詞之後也不會再學。")).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "移除" }));
  await screen.findByText("已移除 4 個詞");
  expect(writes()).toEqual([
    ["set_vocabulary", { terms: ["Keep"] }], ["set_dictionary", { entries: [{ from: "keep", to: "Keep" }] }],
    ["manage_learned_term", { term: "Tauri", action: "dismiss" }], ["manage_learned_term", { term: "Codex", action: "dismiss" }],
  ]);
  expect(screen.queryByText("Manual")).toBeNull(); expect(screen.queryByText("Codex")).toBeNull();
  expect(screen.getByRole("group", { name: "字典來源" })).toBeTruthy();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "新增詞…" }));
});
it("does not confuse identical labels from different sources", async () => {
  terms = ["Tauri"]; render(<Dictionary onOpenLearning={vi.fn()} />); await screen.findAllByText("Tauri");
  selectWord("Tauri");
  const dialog = requestBatchDelete(); fireEvent.click(within(dialog).getByRole("button", { name: "移除" }));
  await screen.findByText("已移除「Tauri」"); expect(screen.getAllByRole("article", { name: "Tauri" })).toHaveLength(1);
  expect(writes()).toEqual([["set_vocabulary", { terms: [] }]]);
});
it("keeps failed and unattempted selections after partial success and retries only those entries", async () => {
  await open(); selectWord("Manual"); fireEvent.click(screen.getByRole("button", { name: "全選" }));
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "set_dictionary" ? Promise.reject("fixture rule failure") : original(command, args));
  const dialog = requestBatchDelete(); fireEvent.click(within(dialog).getByRole("button", { name: "移除" }));
  await screen.findByRole("alert"); expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByText("Manual")).toBeNull(); expect(screen.getByText("已選擇 3 個詞")).toBeTruthy();
  expect(screen.queryByText(/已移除/)).toBeNull();
  invoke.mockImplementation(original); const retry = requestBatchDelete();
  expect(within(retry).getByText("移除 3 個詞？")).toBeTruthy();
  fireEvent.click(within(retry).getByRole("button", { name: "移除" }));
  await screen.findByText("已移除 3 個詞");
  expect(writes().filter(([command]) => command === "set_vocabulary")).toHaveLength(1);
  expect(screen.getByText("字典還沒有詞")).toBeTruthy();
});
it("retains only undismissed learned selections when a later dismiss fails", async () => {
  await open(); fireEvent.click(screen.getByRole("button", { name: "自動新增" }));
  selectWord("Tauri"); fireEvent.click(screen.getByRole("button", { name: "全選" }));
  const original = invoke.getMockImplementation()!;
  invoke.mockImplementation((command, args) => command === "manage_learned_term" && args.term === "Codex" ? Promise.reject("fixture dismiss failure") : original(command, args));
  const dialog = requestBatchDelete(); fireEvent.click(within(dialog).getByRole("button", { name: "移除" }));
  await screen.findByRole("alert"); expect(screen.queryByText("Tauri")).toBeNull();
  expect(screen.getByText("已選擇 1 個詞")).toBeTruthy();
  invoke.mockImplementation(original); const retry = requestBatchDelete();
  expect(within(retry).getByText("移除並不再學習「Codex」？")).toBeTruthy();
  fireEvent.click(within(retry).getByRole("button", { name: "移除" }));
  await screen.findByText("已移除「Codex」，之後不會再學。");
  expect(writes().filter(([command, args]) => command === "manage_learned_term" && args.term === "Tauri")).toHaveLength(1);
});
it("prevents duplicate deletion and cancellation while a batch write is pending", async () => {
  await open(); selectWord("Manual"); const original = invoke.getMockImplementation()!; let finish!: () => void;
  invoke.mockImplementation((command, args) => command === "set_vocabulary" ? new Promise<void>((resolve) => { finish = () => { terms = args.terms; resolve(); }; }) : original(command, args));
  const dialog = requestBatchDelete(); const remove = within(dialog).getByRole("button", { name: "移除" });
  fireEvent.click(remove); fireEvent.click(remove);
  expect((remove as HTMLButtonElement).disabled).toBe(true);
  expect((within(dialog).getByRole("button", { name: "取消" }) as HTMLButtonElement).disabled).toBe(true);
  expect((screen.getByRole("button", { name: "全選" }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent(dialog, new Event("cancel", { cancelable: true }));
  expect(screen.getByRole("dialog")).toBe(dialog); expect(writes()).toHaveLength(1);
  finish(); await screen.findByText("已移除「Manual」");
});
it("ignores an in-flight reload after confirmation opens and preserves the confirmed deletion targets", async () => {
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  await open(); const original = invoke.getMockImplementation()!; let finish!: (terms: string[]) => void;
  invoke.mockImplementation((command, args) => command === "get_vocabulary" ? new Promise<string[]>((resolve) => { finish = resolve; }) : original(command, args));
  act(() => { window.dispatchEvent(new Event("focus")); });
  selectWord("Manual"); const dialog = requestBatchDelete();
  await act(async () => { finish(["Stale"]); });
  expect(screen.queryByText("Stale")).toBeNull(); expect(within(dialog).getByText("移除「Manual」？")).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "移除" }));
  await screen.findByText("已移除「Manual」");
  expect(terms).toEqual([]); expect(screen.queryByText("Manual")).toBeNull(); expect(screen.queryByText("Stale")).toBeNull();
});
it("returns focus to 新增詞 after cancelling even when the click did not focus it (WebKit)", async () => {
  await open();
  const opener = screen.getByRole("button", { name: "新增詞…" });
  (document.activeElement as HTMLElement | null)?.blur();
  fireEvent.click(opener);
  fireEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "取消" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(document.activeElement).toBe(opener);
});

it("does not poll; reloads only after a dictation finishes or the window regains focus", async () => {
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  const interval = vi.spyOn(window, "setInterval");
  await open();
  expect(interval.mock.calls.some(([, delay]) => delay === 3000)).toBe(false);
  const reads = () => invoke.mock.calls.filter(([command]) => command === "get_vocabulary").length;
  const before = reads();
  terms = ["Manual", "Learned later"];
  await waitFor(() => expect(listeners.has("dictation-status")).toBe(true));
  act(() => { listeners.get("dictation-status")!({ payload: { session: 1, phase: "processing", outcome: null, recovery_available: false } }); });
  expect(reads()).toBe(before);
  act(() => { listeners.get("dictation-status")!({ payload: { session: 1, phase: "finished", outcome: "pasted", recovery_available: false } }); });
  await screen.findByText("Learned later");
  terms = ["Manual", "Learned later", "From menu bar"];
  act(() => { window.dispatchEvent(new Event("focus")); });
  await screen.findByText("From menu bar");
  terms = ["Manual", "Learned later", "From menu bar", "While hidden"];
  act(() => { document.dispatchEvent(new Event("visibilitychange")); });
  await screen.findByText("While hidden");
});
it("shows a term that edit-learning proposes while the page stays open", async () => {
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  await open();
  await waitFor(() => expect(listeners.has("dictionary-changed")).toBe(true));
  learning = { ...learning, terms: [...learning.terms, { from: "fly ter", term: "Flutter", active: false, dismissed: false, observations: 1 }] };
  act(() => { listeners.get("dictionary-changed")!({ payload: null }); });
  const cell = await screen.findByRole("article", { name: "Flutter" });
  expect(within(cell).getByText("待確認")).toBeTruthy();
});
it("keeps an open dialog's draft when edit-learning adds a term", async () => {
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  await open(); fireEvent.click(screen.getByRole("button", { name: "新增詞…" }));
  invoke.mockClear();
  listeners.get("dictionary-changed")?.({ payload: null });
  expect(invoke).not.toHaveBeenCalledWith("get_edit_learning");
});
it("keeps an open dialog's draft when the window regains focus", async () => {
  vi.spyOn(document, "visibilityState", "get").mockReturnValue("visible");
  await open(); fireEvent.click(screen.getByRole("button", { name: "新增詞…" }));
  invoke.mockClear();
  act(() => { window.dispatchEvent(new Event("focus")); });
  expect(invoke).not.toHaveBeenCalledWith("get_vocabulary");
});
it("explains that a replacement needs its misheard form instead of asking to retry", async () => {
  await open(); menuAction("Cloude → Claude", "編輯…");
  fireEvent.change(screen.getByLabelText("常被聽成"), { target: { value: "" } });
  fireEvent.submit(screen.getByRole("button", { name: "儲存" }).closest("form")!);
  expect((await screen.findByRole("alert")).textContent).toBe("請填入常被聽成的寫法。");
  expect(writes()).toEqual([]);
});
