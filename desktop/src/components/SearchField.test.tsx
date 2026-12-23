import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { useState } from "react";
import { afterEach, expect, it, vi } from "vitest";
import SearchField from "./SearchField";
import { useFindShortcut } from "../useFindShortcut";

afterEach(cleanup);

function Harness({ onClose, enabled = true }: { onClose: () => void; enabled?: boolean }) {
  const [value, setValue] = useState("");
  const [open, setOpen] = useState(false);
  const [focus, setFocus] = useState(0);
  useFindShortcut(() => { setOpen(true); setFocus((n) => n + 1); }, enabled);
  return open ? <SearchField label="搜尋" placeholder="搜尋…" value={value} onChange={setValue} focusSignal={focus} onClose={() => { setOpen(false); onClose(); }} /> : <p>收起</p>;
}

it("opens with ⌘F, clears in place, and Escape clears before closing", () => {
  const onClose = vi.fn();
  render(<Harness onClose={onClose} />);
  fireEvent.keyDown(window, { key: "f", metaKey: true });
  const input = screen.getByRole("textbox", { name: "搜尋" }) as HTMLInputElement;
  expect(document.activeElement).toBe(input);
  expect(screen.queryByRole("button", { name: "清除搜尋" })).toBeNull();
  fireEvent.change(input, { target: { value: "很長的一段關鍵字" } });
  fireEvent.click(screen.getByRole("button", { name: "清除搜尋" }));
  expect(input.value).toBe("");
  expect(document.activeElement).toBe(input);
  fireEvent.change(input, { target: { value: "會議" } });
  fireEvent.keyDown(input, { key: "Escape" });
  expect(input.value).toBe("");
  expect(onClose).not.toHaveBeenCalled();
  fireEvent.keyDown(input, { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
  expect(screen.getByText("收起")).toBeTruthy();
});

it("leaves ⌘F alone while a dialog is open", () => {
  render(<><dialog open>設定</dialog><Harness onClose={vi.fn()} /></>);
  fireEvent.keyDown(window, { key: "f", metaKey: true });
  expect(screen.queryByRole("textbox", { name: "搜尋" })).toBeNull();
});

it("leaves ⌘F to the system while a confirm alertdialog is open", () => {
  render(<><div role="alertdialog" aria-label="確認清除歷史">清除？</div><Harness onClose={vi.fn()} /></>);
  const event = new KeyboardEvent("keydown", { key: "f", metaKey: true, cancelable: true });
  window.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(false);
  expect(screen.queryByRole("textbox", { name: "搜尋" })).toBeNull();
});

it("only takes ⌘F, not Ctrl+F (cursor right in macOS text fields)", () => {
  render(<Harness onClose={vi.fn()} />);
  const ctrl = new KeyboardEvent("keydown", { key: "f", ctrlKey: true, cancelable: true });
  window.dispatchEvent(ctrl);
  expect(ctrl.defaultPrevented).toBe(false);
  expect(screen.queryByRole("textbox", { name: "搜尋" })).toBeNull();
});

it("does not swallow ⌘F when the page says search cannot open", () => {
  render(<Harness onClose={vi.fn()} enabled={false} />);
  const event = new KeyboardEvent("keydown", { key: "f", metaKey: true, cancelable: true });
  window.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(false);
  expect(screen.queryByRole("textbox", { name: "搜尋" })).toBeNull();
});

it("ignores Escape while an IME is composing", () => {
  const onClose = vi.fn();
  render(<Harness onClose={onClose} />);
  fireEvent.keyDown(window, { key: "f", metaKey: true });
  const input = screen.getByRole("textbox", { name: "搜尋" }) as HTMLInputElement;
  fireEvent.change(input, { target: { value: "ㄏㄨㄟˋ" } });
  fireEvent.keyDown(input, { key: "Escape", isComposing: true });
  fireEvent.keyDown(input, { key: "Escape", keyCode: 229 });
  expect(input.value).toBe("ㄏㄨㄟˋ");
  fireEvent.keyDown(input, { key: "Escape" });
  expect(input.value).toBe("");
  fireEvent.keyDown(input, { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
});

it("opens with ⌘F by physical key when the input source reports another key", () => {
  render(<Harness onClose={vi.fn()} />);
  fireEvent.keyDown(window, { key: "ㄑ", code: "KeyF", metaKey: true });
  expect(screen.getByRole("textbox", { name: "搜尋" })).toBeTruthy();
});
