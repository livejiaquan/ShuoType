import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import TooltipLayer from "./TooltipLayer";
import { FakeMutationObserver } from "../fakeMutationObserver";
afterEach(() => { cleanup(); vi.useRealTimers(); FakeMutationObserver.reset(); });

it("draws its own tooltip for title attributes after a short hover, and hides on click", () => {
  vi.useFakeTimers();
  render(<><TooltipLayer /><button title="Control + Option + T">⌃⌥T</button></>);
  const button = screen.getByRole("button");
  fireEvent.mouseOver(button);
  expect(button.getAttribute("title")).toBeNull();
  expect(button.getAttribute("data-tooltip")).toBe("Control + Option + T");
  expect(screen.queryByRole("tooltip")).toBeNull();
  act(() => { vi.advanceTimersByTime(400); });
  expect(screen.getByRole("tooltip").textContent).toBe("Control + Option + T");
  fireEvent.mouseDown(button);
  expect(screen.queryByRole("tooltip")).toBeNull();
});

it("renders inside an open dialog so the modal top layer does not cover it", () => {
  vi.useFakeTimers();
  render(<><TooltipLayer /><dialog open><button title="關閉">×</button></dialog></>);
  fireEvent.mouseOver(screen.getByRole("button"));
  act(() => { vi.advanceTimersByTime(400); });
  expect(screen.getByRole("tooltip").closest("dialog")).toBeTruthy();
});

it("re-arms after a scroll hides it as soon as the mouse moves again on the same element", () => {
  vi.useFakeTimers();
  render(<><TooltipLayer /><button title="更改快捷鍵">⌃⌥T</button></>);
  const button = screen.getByRole("button");
  fireEvent.mouseOver(button);
  fireEvent.scroll(window);
  act(() => { vi.advanceTimersByTime(400); });
  expect(screen.queryByRole("tooltip")).toBeNull();
  fireEvent.mouseMove(button);
  act(() => { vi.advanceTimersByTime(400); });
  expect(screen.getByRole("tooltip").textContent).toBe("更改快捷鍵");
});

it("shows the tooltip on keyboard focus and keeps an accessible description", () => {
  vi.useFakeTimers();
  render(<><TooltipLayer /><button title="更改快捷鍵">⌃⌥T</button><button>下一個</button></>);
  const [button, next] = screen.getAllByRole("button");
  fireEvent.keyDown(document.body, { key: "Tab" });
  act(() => { button.focus(); });
  expect(button.getAttribute("aria-description")).toBe("更改快捷鍵");
  act(() => { vi.advanceTimersByTime(400); });
  expect(screen.getByRole("tooltip").textContent).toBe("更改快捷鍵");
  act(() => { next.focus(); });
  expect(screen.queryByRole("tooltip")).toBeNull();
});

it("does not show a tooltip when focus is handed back after Esc or a click", () => {
  vi.useFakeTimers();
  render(<><TooltipLayer /><button title="說明">?</button><button>選單項目</button></>);
  const [trigger, item] = screen.getAllByRole("button");
  fireEvent.keyDown(document.body, { key: "Tab" });
  act(() => { item.focus(); });
  fireEvent.keyDown(item, { key: "Escape" });
  act(() => { trigger.focus(); });
  expect(trigger.getAttribute("aria-description")).toBe("說明");
  act(() => { vi.advanceTimersByTime(400); });
  expect(screen.queryByRole("tooltip")).toBeNull();
  act(() => { item.focus(); });
  fireEvent.mouseDown(item);
  act(() => { trigger.focus(); });
  act(() => { vi.advanceTimersByTime(400); });
  expect(screen.queryByRole("tooltip")).toBeNull();
});

it("follows a title that changes while hovered, including the accessible description", async () => {
  FakeMutationObserver.install();
  const Status = ({ text }: { text: string }) => <><TooltipLayer /><button title={text}>●</button></>;
  const { rerender } = render(<Status text="待命中" />);
  const button = screen.getByRole("button");
  fireEvent.mouseOver(button);
  expect((await screen.findByRole("tooltip")).textContent).toBe("待命中");
  expect(button.getAttribute("aria-description")).toBe("待命中");
  rerender(<Status text="錄音中" />);
  FakeMutationObserver.notify();
  expect(screen.getByRole("tooltip").textContent).toBe("錄音中");
  expect(button.getAttribute("title")).toBeNull();
  expect(button.getAttribute("data-tooltip")).toBe("錄音中");
  expect(button.getAttribute("aria-description")).toBe("錄音中");
});

it("follows data-tooltip changes while hovered and hides when the text goes away", async () => {
  FakeMutationObserver.install();
  const Status = ({ text }: { text?: string }) => <><TooltipLayer /><div data-tooltip={text}>狀態</div></>;
  const { rerender } = render(<Status text="待命中" />);
  fireEvent.mouseOver(screen.getByText("狀態"));
  expect((await screen.findByRole("tooltip")).textContent).toBe("待命中");
  rerender(<Status text="處理中" />);
  FakeMutationObserver.notify();
  expect(screen.getByRole("tooltip").textContent).toBe("處理中");
  rerender(<Status />);
  FakeMutationObserver.notify();
  expect(screen.queryByRole("tooltip")).toBeNull();
});

it("keeps an element's own aria-description when its title changes", () => {
  vi.useFakeTimers();
  render(<><TooltipLayer /><button title="甲" aria-description="自己的說明">×</button></>);
  const button = screen.getByRole("button");
  fireEvent.mouseOver(button);
  expect(button.getAttribute("aria-description")).toBe("自己的說明");
});

it("does not cover an open menu with its own button's tooltip (macOS hides it too)", () => {
  vi.useFakeTimers();
  FakeMutationObserver.install();
  const Menu = ({ open }: { open: boolean }) => <><TooltipLayer /><button title="說明" aria-expanded={open}>?</button></>;
  const { rerender } = render(<Menu open={false} />);
  const button = screen.getByRole("button");
  fireEvent.mouseOver(button);
  act(() => { vi.advanceTimersByTime(400); });
  expect(screen.getByRole("tooltip").textContent).toBe("說明");
  // 打開選單：已顯示的提示收起；滑鼠在按鈕上再動也不重新出現。
  rerender(<Menu open />);
  FakeMutationObserver.notify();
  expect(screen.queryByRole("tooltip")).toBeNull();
  fireEvent.mouseDown(button);
  fireEvent.mouseMove(button);
  act(() => { vi.advanceTimersByTime(400); });
  expect(screen.queryByRole("tooltip")).toBeNull();
});
