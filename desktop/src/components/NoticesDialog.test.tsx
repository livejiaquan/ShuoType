import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import NoticesDialog from "./NoticesDialog";
import { parseNotices } from "./notices";
import source from "../../../THIRD_PARTY_NOTICES.md?raw";
afterEach(cleanup);

it("lists components with their licenses instead of the raw Markdown", () => {
  const groups = parseNotices(source);
  expect(groups.map((group) => group.title)).toEqual(["元件", "模型（要用時才下載）", "套件", "授權全文"]);
  const license = (name: string) => groups.flatMap((group) => group.entries).find((entry) => entry.name === name)?.license;
  // 隨 App 出貨的大元件排前面；只改寫了一小段的兩項排在元件最後，名稱寫明用了什麼。
  expect(groups[0]!.entries.map((entry) => entry.name)).toEqual([
    "transcribe.cpp, whisper.cpp / ggml",
    "llama.cpp via llama-cpp-2",
    "libopus 1.6.1 via opus / opusic-sys",
    "OpenCC dictionaries via ferrous-opencc",
    "handy-keys（修改後隨原始碼收錄）",
    "AI 整理規則（改寫自 OpenTypeless）",
    "Apple Intelligence 橋接的建置腳本（改寫自 Handy）",
  ]);
  expect(license("AI 整理規則（改寫自 OpenTypeless）")).toBe("MIT");
  expect(license("Apple Intelligence 橋接的建置腳本（改寫自 Handy）")).toBe("MIT");
  expect(license("transcribe.cpp, whisper.cpp / ggml")).toBe("MIT");
  expect(license("libopus 1.6.1 via opus / opusic-sys")).toBe("BSD-3-Clause");
  expect(license("OpenCC dictionaries via ferrous-opencc")).toBe("Apache-2.0");
  expect(license("qwen3-4b-instruct-2507 (Q4_K_M)")).toBe("Apache-2.0");
  const packages = groups.find((group) => group.title === "套件")!.entries;
  expect(packages.map((entry) => entry.name)).toEqual(["Rust 套件", "npm 套件"]);
  expect(packages[1]!.packages!.find((pkg) => pkg.name === "react")).toEqual({ name: "react", version: expect.stringMatching(/^19\./), license: "MIT" });
});

it("hides the maintainer intro and Markdown marks, and shows full text only after opening an item", () => {
  render(<NoticesDialog source={source} onClose={vi.fn()} />);
  const dialog = screen.getByRole("dialog", { name: "開源授權" });
  expect(screen.getByRole("heading", { name: "開源授權" }).tagName).toBe("H2");
  expect(dialog.textContent).not.toContain("Third-party notices");
  expect(dialog.textContent).not.toContain("ShuoType's MIT license does not replace");
  expect(dialog.textContent).not.toContain("**");
  expect(dialog.textContent).not.toContain("(unverified)");
  const item = screen.getByText("AI 整理規則（改寫自 OpenTypeless）").closest("details")!;
  expect(item.open).toBe(false);
  expect(within(item).getByText("MIT")).toBeTruthy();
  const text = within(item).getByText(/Copyright \(c\) 2025 OpenTypeless Contributors/);
  expect(text.tagName).toBe("PRE");
  expect(text.textContent).toContain("THE SOFTWARE IS PROVIDED");
});

it("lets Tab reach the content, starts focus off the close button, and Escape closes only this dialog", async () => {
  const close = vi.fn(); const outer = vi.fn(); const outerCancel = vi.fn();
  render(<dialog open onKeyDown={outer} onCancel={outerCancel}><NoticesDialog source={source} onClose={close} /></dialog>);
  expect(document.activeElement).toBe(screen.getByRole("heading", { name: "開源授權" }));
  // 內容區可以用 Tab 移進去捲動；按鍵不再被攔成永遠回到 ×。
  expect(screen.getByRole("region", { name: "元件與授權" }).tabIndex).toBe(0);
  const button = screen.getByRole("button", { name: "關閉開源授權" });
  const tab = new KeyboardEvent("keydown", { key: "Tab", bubbles: true, cancelable: true });
  button.dispatchEvent(tab);
  expect(tab.defaultPrevented).toBe(false);
  expect(outer).not.toHaveBeenCalled();
  fireEvent(screen.getByRole("dialog", { name: "開源授權" }), new Event("cancel", { cancelable: true, bubbles: true }));
  await waitFor(() => expect(close).toHaveBeenCalled());
  expect(outerCancel).not.toHaveBeenCalled();
});
