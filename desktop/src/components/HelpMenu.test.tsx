import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import HelpMenu from "./HelpMenu";
afterEach(cleanup);

const setup = () => {
  const onShortcuts = vi.fn(); const onReport = vi.fn();
  render(<><HelpMenu onShortcuts={onShortcuts} onReport={onReport} /><button>外面</button></>);
  return { trigger: screen.getByRole("button", { name: "說明" }), onShortcuts, onReport };
};

it("a mouse click opens the menu without preselecting an item, but Esc and arrows still work", () => {
  const { trigger } = setup();
  fireEvent.click(trigger, { detail: 1 });
  const menu = screen.getByRole("menu");
  expect(document.activeElement).toBe(menu);
  fireEvent.keyDown(menu, { key: "ArrowDown" });
  expect(document.activeElement).toBe(screen.getByRole("menuitem", { name: "快捷鍵設定" }));
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(screen.queryByRole("menu")).toBeNull();
  expect(document.activeElement).toBe(trigger);
});

it("keyboard activation selects the first item", () => {
  const { trigger } = setup();
  fireEvent.click(trigger, { detail: 0 });
  expect(document.activeElement).toBe(screen.getByRole("menuitem", { name: "快捷鍵設定" }));
});

it("choosing an item gives focus back to the ? button before opening the next window", () => {
  const { trigger, onReport } = setup();
  onReport.mockImplementation(() => expect(document.activeElement).toBe(trigger));
  fireEvent.click(trigger, { detail: 0 });
  fireEvent.click(screen.getByRole("menuitem", { name: "回報問題…" }));
  expect(onReport).toHaveBeenCalledOnce();
  expect(screen.queryByRole("menu")).toBeNull();
});

it("closes when focus moves out of the menu", () => {
  const { trigger } = setup();
  fireEvent.click(trigger, { detail: 0 });
  const outside = screen.getByRole("button", { name: "外面" });
  fireEvent.blur(screen.getByRole("menuitem", { name: "快捷鍵設定" }), { relatedTarget: outside });
  expect(screen.queryByRole("menu")).toBeNull();
});
