import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
  act,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import History from "./History";

/** 展開列並打開「詳細資料」（資料收據與處理過程只剩這一個入口）。 */
function openDetails(row: HTMLElement) {
  if (row.getAttribute("aria-expanded") !== "true") fireEvent.click(row);
  fireEvent.click(within(row).getByRole("button", { name: "詳細資料" }));
}

const { invokeMock, listenMock, unlistenMock } = vi.hoisted(() => ({
  invokeMock: vi.fn(),
  listenMock: vi.fn(),
  unlistenMock: vi.fn(),
}));
listenMock.mockResolvedValue(unlistenMock);
vi.mock("@tauri-apps/api/event", () => ({ listen: listenMock }));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

afterEach(() => {
  cleanup();
  invokeMock.mockReset();
});

describe("History feedback labels (SPEC D19)", () => {
  it("shows failover, clipboard and polish-fallback labels on the row", async () => {
    invokeMock.mockImplementation((command: string) => command === "get_history" ? Promise.resolve([
      {ts:"2026-10-20T10:00:00Z",duration_s:1,raw:"換手原文",text:"換手原文",status:"pasted",timings:{stt_provider:"gemini",stt_switched_from:"elevenlabs",notices:["stt_switched","clipboard_not_restored","polish_fallback"]}},
      {ts:"2026-10-20T10:01:00Z",duration_s:1,raw:"正常原文",text:"正常原文",status:"pasted",timings:{stt_provider:"elevenlabs",stt_switched_from:null,notices:[]}},
      {ts:"2026-10-20T10:02:00Z",duration_s:1,raw:"把這段改短",text:"",status:"rewrite_failed"},
    ]) : Promise.resolve(null));
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("換手原文");
    const switched = screen.getByText("已改用其他服務");
    expect(switched.getAttribute("title")).toBe("ElevenLabs → Google Gemini");
    expect(screen.getByText("剪貼簿未還原")).toBeTruthy();
    expect(screen.getByText("已貼原文")).toBeTruthy();
    // 貼上成功是常態，列上不掛標籤；例外狀態才標。
    expect(screen.queryByText("已貼上")).toBeNull();
    // 改寫退回：列上顯示語音指令與「改寫失敗」狀態標籤。
    expect(screen.getByText("把這段改短")).toBeTruthy();
    expect(screen.getByText("改寫失敗")).toBeTruthy();
  });
});

describe("History provider semantics", () => {
  it("shows local and cloud data receipts without field content", async () => {
    invokeMock.mockImplementation((command: string) => command === "get_history" ? Promise.resolve([
      {ts:"2026-10-04T10:00:00Z",duration_s:1,raw:"本機原文",text:"本機原文",status:"pasted",data_receipt:[]},
      {ts:"2026-10-04T10:01:00Z",duration_s:1,raw:"禮拜三，不對，禮拜四見",text:"禮拜四見",status:"pasted",polish:{mode:"intent",provider:"custom",changed:true,outcome:"changed"},data_receipt:[{service:"ElevenLabs",host:"api.elevenlabs.io",fields:["audio"],audio_ms:1000,keyterms:0},{service:"Gemini",host:"generativelanguage.googleapis.com",fields:["transcript","app_category"],chars:12,keyterms:0}],intent_anchors:{added:0,removed:1}},
    ]) : Promise.resolve(null));
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("禮拜四見");
    openDetails(screen.getByText("禮拜四見").closest("article")!);
    expect(screen.getAllByText("資料收據").length).toBeGreaterThan(0);
    expect(screen.getByText(/Gemini → generativelanguage.googleapis.com/)).toBeTruthy();
    expect(screen.getByText(/ElevenLabs → api\.elevenlabs\.io：音訊，1\.0 秒/)).toBeTruthy();
    expect(screen.getByText("重要詞語變動")).toBeTruthy();
    openDetails(screen.getByText("本機原文").closest("article")!);
    expect(screen.getByText("沒有連網，全在這台 Mac 處理")).toBeTruthy();
  });
  const audioStep = (host: string, audio_ms: number) => ({ service: "Groq", host, fields: ["audio"], audio_ms, keyterms: 0 });
  const textStep = (host: string) => ({ service: "custom", host, fields: ["transcript", "app_category"], chars: 12, keyterms: 0 });
  it.each([
    ["Gemini endpoint", [audioStep("api.groq.com", 6200), textStep("generativelanguage.googleapis.com")], "Google Gemini"],
    ["OpenAI endpoint", [audioStep("api.groq.com", 6200), textStep("api.openai.com")], "OpenAI"],
    ["unknown endpoint", [audioStep("api.groq.com", 6200), textStep("llm.example.com")], "自訂服務（OpenAI 相容）"],
    // 只有辨識送到 Gemini、整理沒有送出：不能把辨識服務當成整理服務。
    ["audio-only receipt", [audioStep("generativelanguage.googleapis.com", 6200)], "自訂服務（OpenAI 相容）"],
    ["no receipt", undefined, "自訂服務（OpenAI 相容）"],
  ])("names the polish service from the receipt: %s", async (_name, data_receipt, expected) => {
    invokeMock.mockImplementation((command: string) => command === "get_history" ? Promise.resolve([{ts:"2026-10-04T10:00:00Z",duration_s:6.2,raw:"原文",text:"結果",status:"pasted",data_receipt,polish:{mode:"intent",provider:"custom",changed:true,outcome:"changed"}}]) : Promise.resolve(null));
    render(<History historyEnabled onCopied={vi.fn()} />);
    const row = (await screen.findByText("結果")).closest("article")!;
    openDetails(row);
    expect(screen.getByText("AI 整理服務").nextElementSibling?.textContent).toBe(expected);
  });
  it.each([[6200, "6.2 秒"], [710, "710 ms"]])("writes the receipt's audio length in the same units as the timings: %d", async (audio_ms, expected) => {
    invokeMock.mockImplementation((command: string) => command === "get_history" ? Promise.resolve([{ts:"2026-10-04T10:00:00Z",duration_s:1,raw:"原文",text:"結果",status:"pasted",data_receipt:[audioStep("api.groq.com", audio_ms)]}]) : Promise.resolve(null));
    render(<History historyEnabled onCopied={vi.fn()} />);
    const row = (await screen.findByText("結果")).closest("article")!;
    openDetails(row);
    const receipt = screen.getByText("資料收據").nextElementSibling?.textContent;
    expect(receipt).toContain(`音訊，${expected}`);
    expect(receipt).not.toContain("毫秒");
  });
  it("does not call a sent Codex CLI payload local", async () => {
    invokeMock.mockImplementation((command: string) => command === "get_history" ? Promise.resolve([{ts:"2026-10-04T10:00:00Z",duration_s:1,raw:"原文",text:"結果",status:"pasted",data_receipt:[],polish:{mode:"correct",provider:"codex",changed:true,outcome:"changed",codex_payload_started:true}}]) : Promise.resolve(null));
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("結果");
    openDetails(screen.getByText("結果").closest("article")!);
    expect(screen.getByText("Codex CLI 已送出文字，網域由 CLI 決定")).toBeTruthy();
    expect(screen.queryByText("沒有連網，全在這台 Mac 處理")).toBeNull();
  });
  it("receipts name screen text as text, because organize mode sends more than vocabulary", async () => {
    invokeMock.mockImplementation((command: string) => command === "get_history" ? Promise.resolve([{ts:"2026-10-04T10:00:00Z",duration_s:1,raw:"原文",text:"結果",status:"pasted",data_receipt:[{service:"custom",host:"api.example",fields:["transcript","screen_context"],chars:42}]}]) : Promise.resolve(null));
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("結果");
    openDetails(screen.getByText("結果").closest("article")!);
    expect(screen.getByText(/custom → api\.example：聽寫文字、畫面文字/)).toBeTruthy();
  });
  it("labels the configured provider as selected instead of implying data was sent", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "get_history") {
        return Promise.resolve([
          {
            ts: "2026-07-26T10:00:00.000Z",
            duration_s: 1.2,
            raw: "我們用 Py Torch。",
            text: "我們用 PyTorch。",
            status: "pasted",
            polish: {
              mode: "correct",
              provider: "codex",
              changed: false,
              outcome: "fallback",
              fallback_reason: "local_only",
              codex_payload_started: false,
            },
          },
        ]);
      }
      if (command === "get_pending_result") return Promise.resolve(null);
      return Promise.resolve();
    });

    render(
      <History
        historyEnabled
        onCopied={vi.fn()}
      />,
    );

    await screen.findByText("我們用 PyTorch。");
    const summary = screen.getByText("我們用 PyTorch。");
    const toggle = summary.closest("article");
    expect(toggle).not.toBeNull();
    openDetails(toggle!);

    expect(screen.getByText("AI 整理服務")).toBeTruthy();
    expect(screen.queryByText("文字整理位置")).toBeNull();
    expect(screen.getByText("未整理，保留原文")).toBeTruthy();
    // 「沒有送出」只講一次，不再另外掛一個同義標籤。
    expect(screen.queryByText("未送出文字 · 未用模型額度")).toBeNull();
    expect(screen.getByText("未整理原因")).toBeTruthy();
    expect(screen.getByText("沒有送出：安全檢查先擋下，未用額度")).toBeTruthy();
    expect(screen.queryByText("安全退回原文")).toBeNull();
    expect(screen.getByText("僅限本機已阻擋雲端")).toBeTruthy();
  });

  it("distinguishes an empty candidate set from a blocked Codex request", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "get_history") {
        return Promise.resolve([
          {
            ts: "2026-07-26T10:05:00.000Z",
            duration_s: 0.8,
            raw: "今天用 Rust。",
            text: "今天用 Rust。",
            status: "pasted",
            polish: {
              mode: "correct",
              provider: "codex",
              changed: false,
              outcome: "unchanged",
              codex_payload_started: false,
            },
          },
        ]);
      }
      if (command === "get_pending_result") return Promise.resolve(null);
      return Promise.resolve();
    });

    render(
      <History
        historyEnabled
        onCopied={vi.fn()}
      />,
    );

    await screen.findByText("今天用 Rust。");
    const toggle = screen.getByText("今天用 Rust。").closest("article");
    expect(toggle).not.toBeNull();
    openDetails(toggle!);

    expect(screen.getByText("沒有送出：沒有需要校對的詞，未用額度")).toBeTruthy();
    expect(screen.queryByText("未整理原因")).toBeNull();
  });

  it("shows the actual operation when copying a saved result fails", async () => {
    invokeMock.mockImplementation((command: string) => {
      if (command === "get_history") {
        return Promise.resolve([
          {
            ts: "2026-07-26T10:10:00.000Z",
            duration_s: 0.8,
            raw: "保留文字",
            text: "保留文字",
            status: "pasted",
          },
        ]);
      }
      if (command === "get_pending_result") return Promise.resolve(null);
      if (command === "copy_text") return Promise.reject(new Error("剪貼簿忙碌中"));
      return Promise.resolve();
    });

    render(<History historyEnabled onCopied={vi.fn()} />);

    const copyButton = await screen.findByRole("button", { name: "複製" });
    fireEvent.click(copyButton);

    const alert = await screen.findByRole("alert");
    expect(alert.textContent).toContain("複製失敗：Error: 剪貼簿忙碌中");
    expect(alert.textContent).not.toContain("無法讀取歷史紀錄");
    expect(screen.queryByRole("button", { name: "重新載入" })).toBeNull();
  });

  it("clears a stale copy error when the retry succeeds", async () => {
    let copyAttempts = 0;
    const onCopied = vi.fn();
    invokeMock.mockImplementation((command: string) => {
      if (command === "get_history") {
        return Promise.resolve([
          {
            ts: "2026-07-26T10:15:00.000Z",
            duration_s: 0.8,
            raw: "重試文字",
            text: "重試文字",
            status: "pasted",
          },
        ]);
      }
      if (command === "get_pending_result") return Promise.resolve(null);
      if (command === "copy_text") {
        copyAttempts += 1;
        return copyAttempts === 1
          ? Promise.reject(new Error("剪貼簿忙碌中"))
          : Promise.resolve();
      }
      return Promise.resolve();
    });

    render(<History historyEnabled onCopied={onCopied} />);

    const copyButton = await screen.findByRole("button", { name: "複製" });
    fireEvent.click(copyButton);
    expect(await screen.findByRole("alert")).toBeTruthy();

    fireEvent.click(copyButton);
    await waitFor(() => {
      expect(onCopied).toHaveBeenCalledOnce();
      expect(screen.queryByRole("alert")).toBeNull();
    });
  });
});

const synthetic = [
  { ts: "2026-10-04T09:00:00+08:00", duration_s: 1, raw: "昨天", text: "昨天", status: "pasted", data_receipt: [] },
  { ts: "2026-10-05T10:00:00+08:00", duration_s: 2, raw: "原文", text: "Translation", status: "pasted", mode: "translate", data_receipt: [] },
  { ts: "2026-10-05T11:00:00+08:00", duration_s: 2, raw: "改成條列", text: "一、完成", status: "pasted", mode: "rewrite", data_receipt: [] },
  { ts: "2026-10-05T12:00:00+08:00", duration_s: 2, raw: "", text: "", status: "empty_transcript", recording_id: "synthetic-failed", data_receipt: [] },
];
function fixture(history = synthetic) {
  invokeMock.mockImplementation(async (command) => {
    if (command === "get_history") return history;
    if (command === "get_recordings") return { entries: history.some((entry) => entry.recording_id) ? [{ id: "synthetic-failed", created_at: Date.parse(synthetic[3].ts) / 1000, duration_s: 2, status: "empty_transcript" }] : [], provider: "elevenlabs", history_enabled: true, running_id: null };
    if (command === "retry_recording") return "合成重試結果";
    return null;
  });
}
it("groups chronologically across dates and filters operation types", async () => {
  fixture(); render(<History historyEnabled onCopied={vi.fn()} />);
  await screen.findByText("昨天");
  expect(screen.getAllByRole("heading", { level: 2 }).map((node) => node.textContent)).toEqual(["2026年10月5日", "2026年10月4日"]);
  fireEvent.click(screen.getByRole("button", { name: "翻譯" }));
  expect(screen.getByText("Translation")).toBeTruthy(); expect(screen.queryByText("昨天")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "改寫" }));
  expect(screen.getByText("一、完成")).toBeTruthy(); expect(screen.queryByText("Translation")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "聽寫" }));
  expect(screen.getByText("昨天")).toBeTruthy(); expect(screen.queryByText("一、完成")).toBeNull();
});
it("keeps full selectable text and keyboard actions, and shows the raw text only when it differs", async () => {
  fixture(); render(<History historyEnabled onCopied={vi.fn()} />);
  const text = await screen.findByText("Translation"); const row = text.closest("article")!;
  expect(row.tabIndex).toBe(0); expect(text.classList.contains("hist-text")).toBe(true);
  // 每列只有「複製」和（有錄音時的）⋯；對照、資料收據都不在列上。
  expect(row.querySelector(".history-row-actions button[aria-label='複製']")).toBeTruthy();
  expect(within(row).queryByRole("button", { name: "對照原文" })).toBeNull();
  fireEvent.keyDown(row, { key: "Enter" }); expect(row.getAttribute("aria-expanded")).toBe("true");
  const raw = within(row).getByRole("region", { name: "原文" });
  expect(within(raw).getByText("原文", { selector: "p" })).toBeTruthy();
  // 翻譯的原文跟結果是不同語言，標出改動沒有意義。
  expect(within(row).queryByRole("button", { name: "標出改動" })).toBeNull();
  expect(within(row).queryByText("資料收據")).toBeNull();
  fireEvent.keyDown(row, { key: " " }); expect(row.getAttribute("aria-expanded")).toBe("false");
});
it("marks changes in a dictation result on request", async () => {
  invokeMock.mockImplementation(async (command) => command === "get_history" ? [{ ts: "2026-10-04T10:00:00Z", duration_s: 1, raw: "禮拜三 Cloude", text: "禮拜四 Claude", status: "pasted", polish: { mode: "clean", outcome: "changed" } }] : null);
  render(<History historyEnabled onCopied={vi.fn()} />);
  const row = (await screen.findByText("禮拜四 Claude")).closest("article")!;
  fireEvent.click(row);
  fireEvent.click(within(row).getByRole("button", { name: "標出改動" }));
  expect(row.querySelector("del")?.textContent).toBe("三");
  expect(row.querySelector("mark")?.textContent).toBe("四");
});
it("shows a failed row as one sentence and puts the next step in the expanded row", async () => {
  invokeMock.mockImplementation(async (command) => command === "get_history" ? [{ ts: "2026-10-04T10:00:00Z", duration_s: 1, raw: "", text: "", status: "stt_failed" }] : null);
  render(<History historyEnabled onCopied={vi.fn()} />);
  const row = (await screen.findByText("辨識失敗")).closest("article")!;
  expect(within(row).queryByLabelText("失敗說明")).toBeNull();
  expect(row.querySelectorAll(".pill")).toHaveLength(0);
  expect(within(row).queryByRole("button", { name: "複製" })).toBeNull();
  expect(within(row).queryByLabelText("更多動作")).toBeNull();
  fireEvent.click(row);
  expect(within(row).getByText("到設定的「辨識與 AI 整理」檢查金鑰、網路和額度。")).toBeTruthy();
  expect(row.querySelector(".history-text-grid")).toBeNull();
  openDetails(row);
  expect(within(row).getByText("這筆是舊紀錄，沒有詳細資料。")).toBeTruthy();
  expect(within(row).queryByText(/未記錄/)).toBeNull();
});
it("retries a failed row only after consent and shows its recovered result", async () => {
  fixture(); render(<History historyEnabled onCopied={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識" }));
  expect(invokeMock).not.toHaveBeenCalledWith("retry_recording", expect.anything());
  const confirm = screen.getByRole("group", { name: "確認重新辨識" });
  expect(confirm.textContent).toBe("會把這段錄音再送到 ElevenLabs 辨識，可能再計費。結果不會自動貼上。取消重新辨識");
  fireEvent.click(within(confirm).getByRole("button", { name: "重新辨識" }));
  await screen.findByText("合成重試結果");
  expect(invokeMock).toHaveBeenCalledWith("retry_recording", { id: "synthetic-failed", provider: "elevenlabs" });
  expect(screen.queryByText("歷史錄音")).toBeNull();
});
it("ignores a late recording retry result after cancellation", async () => {
  fixture(); const original = invokeMock.getMockImplementation()!;
  let resolve!: (value: string) => void;
  invokeMock.mockImplementation((command, args) => command === "retry_recording" ? new Promise<string>((done) => { resolve = done; }) : original(command, args));
  render(<History historyEnabled onCopied={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識" }));
  fireEvent.click(within(screen.getByRole("group", { name: "確認重新辨識" })).getByRole("button", { name: "重新辨識" }));
  fireEvent.click(await screen.findByRole("button", { name: "取消重新辨識" }));
  await screen.findByText("已取消重新辨識，錄音仍保留。"); resolve("不應顯示的晚到結果");
  await waitFor(() => expect(screen.queryByText("正在重新辨識…")).toBeNull());
  expect(screen.queryByText("不應顯示的晚到結果")).toBeNull();
});
it("shows empty state, expands search on demand, and cannot clear an empty history", async () => {
  fixture([]); render(<History historyEnabled onCopied={vi.fn()} />);
  await screen.findByText("還沒有聽寫"); expect(screen.queryByRole("textbox")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "搜尋歷史" }));
  fireEvent.change(screen.getByRole("textbox", { name: "搜尋聽寫紀錄" }), { target: { value: "synthetic" } });
  expect(screen.getByText("沒有符合條件的紀錄")).toBeTruthy();
  expect((screen.getByRole("button", { name: "清除歷史…" }) as HTMLButtonElement).disabled).toBe(true);
});
it("summarises retention in one line and sends adjustments to privacy settings", async () => {
  fixture(); const openPrivacy = vi.fn(); render(<History historyEnabled retention="7d" onOpenPrivacy={openPrivacy} onCopied={vi.fn()} />);
  await screen.findByText("昨天");
  expect(screen.getByText("保留：7 天 · 只存在這台 Mac")).toBeTruthy();
  expect(screen.queryByRole("combobox", { name: "歷史保留期限" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "調整" }));
  expect(openPrivacy).toHaveBeenCalledOnce();
  expect(invokeMock).not.toHaveBeenCalledWith("set_history_retention", expect.anything());
});
it("says nothing is retained instead of claiming a local copy", async () => {
  fixture(); render(<History historyEnabled retention="none" onCopied={vi.fn()} />);
  await screen.findByText("昨天");
  expect(screen.getByText("不保留歷史")).toBeTruthy();
  expect(screen.queryByText(/只存在這台 Mac/)).toBeNull();
});
it("renders recordings with no text history as retryable rows", async () => {
  fixture([]); const original = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation((command, args) => command === "get_recordings" ? Promise.resolve({ entries: [{ id: "orphan", created_at: Date.parse(synthetic[3].ts) / 1000, duration_s: 2, status: "interrupted" }], provider: "local", history_enabled: true, running_id: null }) : original(command, args));
  render(<History historyEnabled onCopied={vi.fn()} />);
  await screen.findByText("處理中斷或尚未完成"); expect(screen.getByRole("button", { name: "重新辨識" })).toBeTruthy();
  expect(screen.queryByText("還沒有聽寫")).toBeNull();
});
it("reloads a failed history load and confirms clear in a dialog", async () => {
  fixture(); const original = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation((command, args) => command === "get_history" ? Promise.reject("synthetic read error") : original(command, args));
  render(<History historyEnabled onCopied={vi.fn()} />);
  await screen.findByRole("alert"); invokeMock.mockImplementation(original);
  fireEvent.click(screen.getByRole("button", { name: "重新載入" })); await screen.findByText("昨天");
  fireEvent.click(screen.getByRole("button", { name: "清除歷史…" }));
  expect(invokeMock).not.toHaveBeenCalledWith("clear_history");
  const dialog = document.querySelector("dialog[open]") as HTMLDialogElement;
  expect(within(dialog).getByRole("heading", { name: "清除所有歷史紀錄？" })).toBeTruthy();
  fireEvent.click(within(dialog).getByRole("button", { name: "清除" }));
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("clear_history"));
});
it("debounces history search and sends query to the backend", async () => {
  fixture(); render(<History historyEnabled onCopied={vi.fn()} />);
  await screen.findByText("昨天");
  fireEvent.click(screen.getByRole("button", {name:"搜尋歷史"}));
  const input = screen.getByRole("textbox", {name:"搜尋聽寫紀錄"});
  fireEvent.change(input, {target:{value:"Older"}});
  expect(invokeMock).not.toHaveBeenCalledWith("get_history", {n:200,query:"Older"});
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("get_history", {n:200,query:"Older"}));
});
it("marks an unsaved recording and never offers retry", async () => {
  fixture();
  const original = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation((command,args) => command === "get_history" ? Promise.resolve([{...synthetic[3],recording_save_failed:true}]) : original(command,args));
  render(<History historyEnabled onCopied={vi.fn()} />);
  const row = await screen.findByRole("article"); openDetails(row);
  expect(within(row).getByText("沒有保存")).toBeTruthy();
  expect(screen.queryByRole("button",{name:"重新辨識"})).toBeNull();
});

it("refreshes pending recovery on a finished event without remounting or showing the empty state", async () => {
  fixture([]);
  render(<History historyEnabled onCopied={vi.fn()} />);
  await screen.findByText("還沒有聽寫");
  const original = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation((command, args) => command === "get_pending_result"
    ? Promise.resolve({ raw: "恢復結果", text: "恢復結果", reason: "paste_failed" })
    : original(command, args));
  const callback = listenMock.mock.calls[listenMock.mock.calls.length - 1][1];
  await act(async () => callback({ payload: { session: 1, phase: "finished", outcome: "paste_failed", recovery_available: true } }));
  const pending = await screen.findByRole("region", { name: "還沒貼上的文字" });
  expect(within(pending).getByText("恢復結果")).toBeTruthy();
  expect(screen.queryByText("還沒有聽寫")).toBeNull();
});

it("shows receipt and processing in one details list and the selected engine only once", async () => {
  invokeMock.mockImplementation(async (command) => command === "get_history" ? [{
    ...synthetic[0], polish: { mode: "clean", provider: "apple", outcome: "unchanged" },
  }] : null);
  render(<History historyEnabled onCopied={vi.fn()} />);
  const row = (await screen.findByText("昨天")).closest("article")!;
  fireEvent.click(row);
  expect(row.querySelector("dl")).toBeNull();
  openDetails(row);
  const terms = [...row.querySelectorAll("dl dt")].map((node) => node.textContent);
  expect(terms).toEqual(["資料收據", "AI 整理", "AI 整理服務", "結果"]);
  expect(within(row).getAllByText("Apple Intelligence")).toHaveLength(1);
  fireEvent.click(within(row).getByRole("button", { name: "隱藏詳細資料" }));
  expect(row.querySelector("dl")).toBeNull();
});

it.each([
  ["whisper-large-v3", "Whisper Large v3"], ["whisper-large-v3-turbo", "Whisper Large v3 Turbo"], ["nova-3", "Nova-3"],
  ["gpt-transcribe", "GPT Transcribe"], ["gpt-4o-mini-transcribe", "GPT-4o mini Transcribe"], ["voxtral-mini-latest", "Voxtral Mini Transcribe"],
])("shows the readable label for cloud model %s in history details", async (id, label) => {
  invokeMock.mockImplementation(async (command) => command === "get_history" ? [{ ...synthetic[0], timings: { stt_model: id } }] : null);
  render(<History historyEnabled onCopied={vi.fn()} />);
  const row = (await screen.findByText("昨天")).closest("article")!;
  openDetails(row);
  expect(within(row).getByText(label)).toBeTruthy();
});

it("f04 clearing history invalidates late search and pending responses", async () => {
  fixture([synthetic[0]]);
  const original = invokeMock.getMockImplementation()!;
  let finishSearch!: (rows: typeof synthetic) => void;
  let cleared = false;
  invokeMock.mockImplementation((command, args) => {
    if (command === "clear_history") { cleared = true; return Promise.resolve(); }
    if (command === "get_history" && args?.query) return new Promise((resolve) => { finishSearch = resolve; });
    if (command === "get_history" && cleared) return Promise.resolve([]);
    return original(command, args);
  });
  render(<History historyEnabled onCopied={vi.fn()} />);
  await screen.findByText("昨天");
  fireEvent.click(screen.getByRole("button", { name: "搜尋歷史" }));
  fireEvent.change(screen.getByLabelText("搜尋聽寫紀錄"), { target: { value: "昨天" } });
  await waitFor(() => expect(finishSearch).toBeTypeOf("function"));
  fireEvent.click(screen.getByRole("button", { name: "清除歷史…" }));
  fireEvent.click(within(document.querySelector("dialog[open]") as HTMLElement).getByRole("button", { name: "清除" }));
  await waitFor(() => expect(document.querySelector("dialog")).toBeNull());
  await act(async () => { finishSearch([synthetic[0]]); });
  expect(screen.queryByText("昨天")).toBeNull();
});

it("f04 an external retention clear invalidates text and recording caches", async () => {
  fixture();
  const original = invokeMock.getMockImplementation()!;
  let cleared = false;
  invokeMock.mockImplementation((command, args) => {
    if (cleared && command === "get_history") return Promise.resolve([]);
    if (cleared && command === "get_recordings") return Promise.resolve({ entries: [], provider: "local", history_enabled: true, running_id: null });
    return original(command, args);
  });
  render(<History historyEnabled onCopied={vi.fn()} />);
  await screen.findByText("昨天");
  expect(screen.getByText("辨識服務沒有回傳文字")).toBeTruthy();
  cleared = true;
  act(() => { window.dispatchEvent(new Event("shuotype-history-changed")); });
  await waitFor(() => expect(screen.queryByText("昨天")).toBeNull());
  expect(screen.queryByText("辨識服務沒有回傳文字")).toBeNull();
});

it("f06 hides the retention line and warns once when saving is disabled", async () => {
  fixture();
  const openPrivacy = vi.fn();
  render(<History historyEnabled={false} retention="7d" onOpenPrivacy={openPrivacy} onCopied={vi.fn()} />);
  await screen.findByText("昨天");
  expect(screen.queryByText(/保留：/)).toBeNull();
  const status = screen.getByRole("status");
  expect(status.textContent).toBe("歷史紀錄已關閉，新的聽寫不會保存。調整");
  fireEvent.click(within(status).getByRole("button", { name: "調整" }));
  expect(openPrivacy).toHaveBeenCalledOnce();
  expect(screen.queryByRole("checkbox")).toBeNull();
});

it("f04 preserves recording actions when deleting one recording fails", async () => {
  fixture();
  const original = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation((command, args) => command === "delete_recording" ? Promise.reject("fixture delete failure") : original(command, args));
  render(<History historyEnabled onCopied={vi.fn()} />);
  const row = (await screen.findByText("辨識服務沒有回傳文字")).closest("article")!;
  fireEvent.click(within(row).getByLabelText("更多動作"));
  fireEvent.click(within(row).getByRole("button", { name: "刪除錄音…" }));
  fireEvent.click(within(within(row).getByRole("group", { name: "確認刪除錄音" })).getByRole("button", { name: "刪除" }));
  await screen.findByText(/刪除失敗：fixture delete failure/);
  expect(within(row).getByRole("button", { name: "重新辨識" })).toBeTruthy();
});

it("closes the row menu after choosing an item, clicking outside, or pressing Escape", async () => {
  fixture();
  render(<History historyEnabled onCopied={vi.fn()} />);
  const row = (await screen.findByText("辨識服務沒有回傳文字")).closest("article")!;
  const menu = within(row).getByLabelText("更多動作").closest("details")!;
  fireEvent.click(within(row).getByLabelText("更多動作"));
  menu.open = true;
  fireEvent.click(within(row).getByRole("button", { name: "重新辨識…" }));
  expect(menu.open).toBe(false);
  expect(within(row).getByRole("group", { name: "確認重新辨識" })).toBeTruthy();

  menu.open = true;
  fireEvent.pointerDown(document.body);
  expect(menu.open).toBe(false);

  menu.open = true;
  fireEvent.keyDown(within(row).getByLabelText("更多動作"), { key: "Escape" });
  expect(menu.open).toBe(false);
  expect(document.activeElement).toBe(within(row).getByLabelText("更多動作"));
});

it("cancels the retry confirmation with Escape", async () => {
  fixture();
  render(<History historyEnabled onCopied={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識" }));
  const confirm = screen.getByRole("group", { name: "確認重新辨識" });
  fireEvent.keyDown(within(confirm).getByRole("button", { name: "取消" }), { key: "Escape" });
  expect(screen.queryByRole("group", { name: "確認重新辨識" })).toBeNull();
  expect(invokeMock).not.toHaveBeenCalledWith("retry_recording", expect.anything());
});

it("opens the clear-history dialog from one button and returns focus when cancelled", async () => {
  fixture();
  render(<History historyEnabled onCopied={vi.fn()} />);
  await screen.findByText("辨識服務沒有回傳文字");
  expect(screen.queryByRole("button", { name: "歷史選單" })).toBeNull();
  const trigger = screen.getByRole("button", { name: "清除歷史…" });
  fireEvent.click(trigger);
  const dialog = document.querySelector("dialog[open]") as HTMLDialogElement;
  expect(dialog.textContent).toContain("這台 Mac 上的聽寫文字和錄音都會刪除，無法復原。");
  fireEvent(dialog, new Event("cancel", { cancelable: true }));
  await waitFor(() => expect(document.querySelector("dialog")).toBeNull());
  expect(document.activeElement).toBe(trigger);
  expect(invokeMock).not.toHaveBeenCalledWith("clear_history");
});

it("offers to remember a correction only after selecting words in that row", async () => {
  fixture();
  render(<History historyEnabled onCopied={vi.fn()} />);
  const text = await screen.findByText("昨天");
  expect(screen.queryByRole("button", { name: "記住正確用語…" })).toBeNull();
  const selection = vi.spyOn(window, "getSelection").mockReturnValue({ toString: () => "昨天", anchorNode: text.firstChild } as unknown as Selection);
  act(() => { document.dispatchEvent(new Event("selectionchange")); });
  const row = text.closest("article")!;
  fireEvent.click(within(row).getByRole("button", { name: "記住正確用語…" }));
  expect((within(row).getByLabelText("常被聽成") as HTMLInputElement).value).toBe("昨天");
  selection.mockReturnValue({ toString: () => "", anchorNode: null } as unknown as Selection);
  act(() => { document.dispatchEvent(new Event("selectionchange")); });
  // 表單打開後，就算選取消失也留著。
  expect(within(row).getByLabelText("應該是")).toBeTruthy();
  selection.mockRestore();
});

it("discards the displayed recovery ID even when a newer result is queued", async () => {
  fixture([]);
  const original = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation((command, args) => command === "get_pending_result"
    ? Promise.resolve({ recovery_id: 41, raw: "A", text: "A", reason: "paste_failed" })
    : original(command, args));
  render(<History historyEnabled onCopied={vi.fn()} />);
  const region = await screen.findByRole("region", { name: "還沒貼上的文字" });
  fireEvent.click(within(region).getByRole("button", { name: "刪除" }));
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("clear_pending_result", { recoveryId: 41 }));
});

it("discloses Gemini audio destination and possible billing before a history retry", async () => {
  fixture();
  const original = invokeMock.getMockImplementation()!;
  invokeMock.mockImplementation(async (cmd, args) => cmd === "get_recordings" ? { ...(await original(cmd, args)), provider: "gemini" } : original(cmd, args));
  render(<History historyEnabled onCopied={vi.fn()} />);
  fireEvent.click(await screen.findByRole("button", { name: "重新辨識" }));
  const consent = screen.getByRole("group", { name: "確認重新辨識" });
  expect(consent.textContent).toContain("Google Gemini");
  expect(consent.textContent).toContain("可能再計費");
  expect(consent.textContent).not.toContain("本機");
  fireEvent.click(within(consent).getByRole("button", { name: "重新辨識" }));
  await screen.findByText("合成重試結果");
  expect(invokeMock).toHaveBeenCalledWith("retry_recording", { id: "synthetic-failed", provider: "gemini" });
});

it.each([true, false])("shows and copies a failed translation source with history enabled=%s", async (historyEnabled) => {
  invokeMock.mockImplementation(async (command) => {
    if (command === "get_history") return historyEnabled ? [{ts:"2026-10-18T10:00:00Z", duration_s:1, raw:"保留的中文原文", text:"保留的中文原文", status:"translate_failed", mode:"translate", data_receipt:[]}] : [];
    if (command === "get_pending_result") return historyEnabled ? null : {recovery_id:99, raw:"保留的中文原文", text:"保留的中文原文", reason:"translate_failed"};
    return null;
  });
  render(<History historyEnabled={historyEnabled} onCopied={vi.fn()} />);
  await screen.findByText("保留的中文原文");
  expect(screen.getByText(historyEnabled ? "翻譯失敗" : /翻譯失敗，原文可以複製。ShuoType 關閉後就會消失。/)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", {name:"複製"}));
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("copy_text", {text:"保留的中文原文"}));
});

describe("History paging", () => {
  const rows = (count: number, offset = 0) => Array.from({ length: count }, (_, index) => ({
    ts: new Date(Date.UTC(2026, 9, 1) + (offset + index) * 60_000).toISOString(), duration_s: 1, raw: `原文 ${offset + index}`, text: `結果 ${offset + index}`, status: "pasted",
  }));
  it("loads 200 more records on demand instead of silently stopping at 200", async () => {
    invokeMock.mockImplementation((command: string, args?: { n: number }) => command === "get_history" ? Promise.resolve(rows(Math.min(args?.n ?? 0, 250))) : Promise.resolve(null));
    render(<History onCopied={vi.fn()} historyEnabled />);
    fireEvent.click(await screen.findByRole("button", { name: "載入更多" }, { timeout: 5000 }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("get_history", { n: 400 }));
    // 回來的筆數少於要求：已經是全部，不再顯示按鈕。
    await waitFor(() => expect(screen.queryByRole("button", { name: "載入更多" })).toBeNull(), { timeout: 5000 });
    expect(screen.getAllByRole("article")).toHaveLength(250);
  }, 20_000);
  it("hides the button when everything fits in the first page", async () => {
    invokeMock.mockImplementation((command: string) => command === "get_history" ? Promise.resolve(rows(3)) : Promise.resolve(null));
    render(<History onCopied={vi.fn()} historyEnabled />);
    await screen.findAllByRole("article");
    expect(screen.queryByRole("button", { name: "載入更多" })).toBeNull();
  });
});

it("keeps the list on screen while a new search is loading instead of flashing a loading state", async () => {
  let resolveSearch: (rows: unknown[]) => void = () => {};
  invokeMock.mockImplementation((command: string, args?: { query?: string }) => {
    if (command !== "get_history") return Promise.resolve(null);
    if (!args?.query) return Promise.resolve([{ ts: "2026-10-04T10:00:00Z", duration_s: 1, raw: "明天開會", text: "明天開會", status: "pasted" }, { ts: "2026-10-04T10:01:00Z", duration_s: 1, raw: "晚餐", text: "晚餐", status: "pasted" }]);
    return new Promise((resolve) => { resolveSearch = resolve; });
  });
  render(<History onCopied={vi.fn()} historyEnabled />);
  await screen.findByText("晚餐");
  fireEvent.click(screen.getByRole("button", { name: "搜尋歷史" }));
  fireEvent.change(screen.getByLabelText("搜尋聽寫紀錄"), { target: { value: "開會" } });
  await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("get_history", { n: 200, query: "開會" }));
  expect(screen.queryByText("正在載入歷史紀錄…")).toBeNull();
  expect(screen.getByText("明天開會")).toBeTruthy();
  await act(async () => { resolveSearch([{ ts: "2026-10-04T10:00:00Z", duration_s: 1, raw: "明天開會", text: "明天開會", status: "pasted" }]); });
  expect(screen.getByText("明天開會")).toBeTruthy();
});

/** 列上的摘要文字（展開後同一段文字會在細節裡再出現一次）。 */
const rowOf = (text: string) => [...document.querySelectorAll(".hist-text")].find((node) => node.textContent === text)!.closest("article")!;

describe("History row identity and recordings errors", () => {
  it("clears a stale recordings error once a later load succeeds", async () => {
    fixture();
    const original = invokeMock.getMockImplementation()!;
    let failRecordings = true;
    invokeMock.mockImplementation((command, args) => command === "get_recordings" && failRecordings ? Promise.reject("fixture recordings failure") : original(command, args));
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText(/無法讀取錄音：fixture recordings failure/);
    failRecordings = false;
    fireEvent.click(screen.getByRole("button", { name: "重試" }));
    await waitFor(() => expect(screen.queryByText(/無法讀取錄音/)).toBeNull());
  });

  it("keeps a row expanded when a newer record is prepended", async () => {
    const older = [
      { ts: "2026-10-04T09:00:00Z", duration_s: 1, raw: "第一筆原文", text: "第一筆", status: "pasted" },
      { ts: "2026-10-04T08:00:00Z", duration_s: 1, raw: "第二筆原文", text: "第二筆", status: "pasted" },
    ];
    let history = older;
    invokeMock.mockImplementation(async (command) => command === "get_history" ? history : null);
    render(<History historyEnabled onCopied={vi.fn()} />);
    const row = (await screen.findByText("第二筆")).closest("article")!;
    fireEvent.click(row);
    expect(row.getAttribute("aria-expanded")).toBe("true");
    history = [{ ts: "2026-10-04T10:00:00Z", duration_s: 1, raw: "新的一筆", text: "新的一筆", status: "pasted" }, ...older];
    const callback = listenMock.mock.calls[listenMock.mock.calls.length - 1][1];
    await act(async () => callback({ payload: { session: 1, phase: "finished" } }));
    await waitFor(() => expect(rowOf("新的一筆")).toBeTruthy());
    expect(rowOf("第二筆").getAttribute("aria-expanded")).toBe("true");
    expect(rowOf("第一筆").getAttribute("aria-expanded")).toBe("false");
    expect(rowOf("新的一筆").getAttribute("aria-expanded")).toBe("false");
  });

  it("uses delivery_id as the row identity even when the text changes", async () => {
    let history = [{ ts: "2026-10-04T09:00:00Z", duration_s: 1, raw: "原文", text: "舊文字", status: "pasted", delivery_id: 7 }];
    invokeMock.mockImplementation(async (command) => command === "get_history" ? history : null);
    render(<History historyEnabled onCopied={vi.fn()} />);
    fireEvent.click((await screen.findByText("舊文字")).closest("article")!);
    history = [{ ...history[0], text: "改過的文字" }];
    const callback = listenMock.mock.calls[listenMock.mock.calls.length - 1][1];
    await act(async () => callback({ payload: { session: 1, phase: "finished" } }));
    await waitFor(() => expect(rowOf("改過的文字").getAttribute("aria-expanded")).toBe("true"));
  });

  it("does not reformat dates when the parent re-renders with the same data", async () => {
    fixture();
    const { rerender } = render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("昨天");
    await waitFor(() => expect(screen.getByText("辨識服務沒有回傳文字")).toBeTruthy());
    const spy = vi.spyOn(Date.prototype, "toLocaleDateString");
    rerender(<History historyEnabled onCopied={vi.fn()} />);
    rerender(<History historyEnabled onCopied={vi.fn()} />);
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });
});

describe("History single-entry delete", () => {
  /** 後端會給每筆 id；刪除後重讀拿到的就是少了那筆的清單。 */
  function deletable() {
    let history = [
      { id: "h-text", ts: "2026-10-05T09:00:00+08:00", duration_s: 1, raw: "要刪的", text: "要刪的", status: "pasted" },
      { id: "h-keep", ts: "2026-10-05T10:00:00+08:00", duration_s: 1, raw: "留著的", text: "留著的", status: "pasted" },
      { id: "h-audio", ts: "2026-10-05T11:00:00+08:00", duration_s: 2, raw: "有錄音", text: "有錄音", status: "pasted", recording_id: "rec-audio" },
    ];
    let recordings = [{ id: "rec-audio", created_at: Date.parse("2026-10-05T11:00:00+08:00") / 1000, duration_s: 2, status: "pasted" }];
    invokeMock.mockImplementation(async (command: string, args?: { id?: string }) => {
      if (command === "get_history") return history;
      if (command === "get_recordings") return { entries: recordings, provider: "local", history_enabled: true, running_id: null };
      if (command === "history_entry_deletes_recording") {
        const target = history.find((entry) => entry.id === args?.id);
        if (!target) throw "找不到這筆紀錄，可能已經刪除或過期。";
        return Boolean(target.recording_id) && !history.some((entry) => entry !== target && entry.recording_id === target.recording_id);
      }
      if (command === "delete_history_entry") {
        const deleted = history.find((entry) => entry.id === args?.id);
        if (!deleted) throw "找不到這筆紀錄，可能已經刪除或過期。";
        history = history.filter((entry) => entry !== deleted);
        recordings = recordings.filter((recording) => recording.id !== deleted.recording_id);
        return null;
      }
      return null;
    });
  }
  function openDelete(text: string) {
    const row = rowOf(text);
    fireEvent.click(within(row).getByLabelText("更多動作"));
    fireEvent.click(within(row).getByRole("button", { name: "刪除…" }));
    return document.querySelector("dialog[open]") as HTMLDialogElement;
  }

  it("deletes one row only after confirming, and the list updates", async () => {
    deletable();
    const changed = vi.fn();
    window.addEventListener("shuotype-history-changed", changed);
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("要刪的");
    const dialog = openDelete("要刪的");
    expect(invokeMock).not.toHaveBeenCalledWith("delete_history_entry", expect.anything());
    expect(within(dialog).getByRole("heading", { name: "刪除這筆紀錄？" })).toBeTruthy();
    expect(dialog.textContent).toContain("這筆紀錄會從歷史刪除，無法復原。");
    fireEvent.click(within(dialog).getByRole("button", { name: "刪除" }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith("delete_history_entry", { id: "h-text" }));
    await waitFor(() => expect(screen.queryByText("要刪的")).toBeNull());
    expect(screen.getByText("留著的")).toBeTruthy();
    expect(document.querySelector("dialog")).toBeNull();
    // 那一列的 ⋯ 已經不在，焦點回到頁首的搜尋鈕，不會掉到 body。
    expect(document.activeElement).toBe(screen.getByLabelText("搜尋歷史"));
    // 主視窗橫幅與首頁統計照一般變動重讀；歷史頁自己已更新，不整頁清空重載。
    expect(changed).toHaveBeenCalledOnce();
    expect(changed.mock.calls[0][0].detail).toEqual({ cleared: false, entryDeleted: true });
    expect(screen.queryByText("正在載入歷史紀錄…")).toBeNull();
    window.removeEventListener("shuotype-history-changed", changed);
  });

  it("keeps the row when cancelled and returns focus to its menu", async () => {
    deletable();
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("要刪的");
    const dialog = openDelete("要刪的");
    fireEvent.click(within(dialog).getByRole("button", { name: "取消" }));
    await waitFor(() => expect(document.querySelector("dialog")).toBeNull());
    expect(document.activeElement).toBe(within(rowOf("要刪的")).getByLabelText("更多動作"));
    // Esc（dialog 的 cancel 事件）也一樣不刪。
    fireEvent(openDelete("要刪的"), new Event("cancel", { cancelable: true }));
    await waitFor(() => expect(document.querySelector("dialog")).toBeNull());
    expect(invokeMock).not.toHaveBeenCalledWith("delete_history_entry", expect.anything());
    expect(screen.getByText("要刪的")).toBeTruthy();
  });

  it("says the recording goes too, and keeps the recording menu items", async () => {
    deletable();
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("有錄音");
    await waitFor(() => expect(within(rowOf("有錄音")).getByRole("button", { name: "重新辨識…" })).toBeTruthy());
    const row = rowOf("有錄音");
    fireEvent.click(within(row).getByLabelText("更多動作"));
    expect(within(row).getByRole("button", { name: "刪除錄音…" })).toBeTruthy();
    fireEvent.click(within(row).getByRole("button", { name: "刪除…" }));
    // 錄音會不會一起刪由後端看整個歷史檔判斷，問完才開對話框。
    await waitFor(() => expect(document.querySelector("dialog[open]")).toBeTruthy());
    expect(invokeMock).toHaveBeenCalledWith("history_entry_deletes_recording", { id: "h-audio" });
    const dialog = document.querySelector("dialog[open]") as HTMLDialogElement;
    expect(dialog.textContent).toContain("這筆紀錄和錄音都會刪除，無法復原。");
    const recordingLoads = () => invokeMock.mock.calls.filter(([command]) => command === "get_recordings").length;
    const before = recordingLoads();
    fireEvent.click(within(dialog).getByRole("button", { name: "刪除" }));
    await waitFor(() => expect(screen.queryByText("有錄音")).toBeNull());
    await waitFor(() => expect(recordingLoads()).toBeGreaterThan(before));
  });

  it("does not promise the recording goes when another row outside the loaded list still uses it", async () => {
    deletable();
    const original = invokeMock.getMockImplementation()!;
    // 搜尋中只載入了補回的那筆；原本失敗、共用同一段錄音的那筆不在畫面上，後端說錄音會留著。
    invokeMock.mockImplementation((command, args) => command === "history_entry_deletes_recording" ? Promise.resolve(false) : original(command, args));
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("有錄音");
    await waitFor(() => expect(within(rowOf("有錄音")).getByRole("button", { name: "重新辨識…" })).toBeTruthy());
    const row = rowOf("有錄音");
    fireEvent.click(within(row).getByLabelText("更多動作"));
    fireEvent.click(within(row).getByRole("button", { name: "刪除…" }));
    await waitFor(() => expect(document.querySelector("dialog[open]")).toBeTruthy());
    const dialog = document.querySelector("dialog[open]") as HTMLDialogElement;
    expect(dialog.textContent).toContain("這筆紀錄會從歷史刪除，無法復原。");
    expect(dialog.textContent).not.toContain("錄音都會刪除");
  });

  it("hedges about the recording when the backend cannot tell", async () => {
    deletable();
    const original = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((command, args) => command === "history_entry_deletes_recording" ? Promise.reject("讀不到歷史") : original(command, args));
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("有錄音");
    await waitFor(() => expect(within(rowOf("有錄音")).getByRole("button", { name: "重新辨識…" })).toBeTruthy());
    const row = rowOf("有錄音");
    fireEvent.click(within(row).getByLabelText("更多動作"));
    fireEvent.click(within(row).getByRole("button", { name: "刪除…" }));
    await waitFor(() => expect(document.querySelector("dialog[open]")).toBeTruthy());
    expect(document.querySelector("dialog[open]")!.textContent).toContain("沒有其他紀錄用到的錄音也會一起刪");
  });

  it("shows why it failed and offers a reload when the row is already gone", async () => {
    deletable();
    const original = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((command, args) => command === "delete_history_entry" ? Promise.reject("找不到這筆紀錄，可能已經刪除或過期。") : original(command, args));
    render(<History historyEnabled onCopied={vi.fn()} />);
    await screen.findByText("要刪的");
    fireEvent.click(within(openDelete("要刪的")).getByRole("button", { name: "刪除" }));
    expect((await screen.findByRole("alert")).textContent).toContain("刪除失敗：找不到這筆紀錄，可能已經刪除或過期。");
    expect(screen.getByRole("button", { name: "重新載入" })).toBeTruthy();
    expect(document.querySelector("dialog")).toBeNull();
  });

  it("offers no 刪除 for a recording that has no history entry", async () => {
    fixture([]); const original = invokeMock.getMockImplementation()!;
    invokeMock.mockImplementation((command, args) => command === "get_recordings" ? Promise.resolve({ entries: [{ id: "orphan", created_at: Date.parse(synthetic[3].ts) / 1000, duration_s: 2, status: "interrupted" }], provider: "local", history_enabled: true, running_id: null }) : original(command, args));
    render(<History historyEnabled onCopied={vi.fn()} />);
    const row = (await screen.findByText("處理中斷或尚未完成")).closest("article")!;
    fireEvent.click(within(row).getByLabelText("更多動作"));
    expect(within(row).getByRole("button", { name: "刪除錄音…" })).toBeTruthy();
    expect(within(row).queryByRole("button", { name: "刪除…" })).toBeNull();
  });
});
