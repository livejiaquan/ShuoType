import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import ErrorBoundary from "./ErrorBoundary";

afterEach(() => { cleanup(); vi.restoreAllMocks(); });

function Broken(): never {
  throw new Error("render failed");
}

it("shows the page when nothing fails", () => {
  render(<ErrorBoundary><p>首頁</p></ErrorBoundary>);
  expect(screen.getByText("首頁")).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});

it("replaces a crashed page with a reload prompt instead of a blank window", () => {
  // React 會把接住的例外印到 console.error；測試輸出不需要它。
  vi.spyOn(console, "error").mockImplementation(() => {});
  const onReload = vi.fn();
  render(<ErrorBoundary onReload={onReload}><Broken /></ErrorBoundary>);
  expect(screen.getByRole("alert").textContent).toContain("這個視窗出了問題");
  fireEvent.click(screen.getByRole("button", { name: "重新載入" }));
  expect(onReload).toHaveBeenCalledTimes(1);
});
