import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import HistoryDiff from "./HistoryDiff";
afterEach(cleanup);
it("shows the raw text, marks inline edits on request and copies the exact raw text", () => {
  const copy = vi.fn();
  const { container } = render(<HistoryDiff raw="禮拜三 Cloude" final="禮拜四 Claude" onCopy={copy} />);
  expect(screen.getByText("禮拜三 Cloude")).toBeTruthy();
  expect(screen.queryByText("禮拜四 Claude")).toBeNull();
  const toggle = screen.getByRole("button", { name: "標出改動" });
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-pressed")).toBe("true");
  expect(container.querySelector("del")?.textContent).toBe("三");
  expect(container.querySelector("mark")?.textContent).toBe("四");
  fireEvent.click(toggle);
  expect(container.querySelector("del")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "複製原文" }));
  expect(copy).toHaveBeenCalledWith("禮拜三 Cloude");
});
it("offers no change marking when raw and result are not comparable", () => {
  render(<HistoryDiff raw="請改成條列" final="一、完成" rawLabel="語音指令" allowDiff={false} onCopy={vi.fn()} />);
  expect(screen.getByRole("region", { name: "語音指令" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "標出改動" })).toBeNull();
  expect(screen.getByRole("button", { name: "複製語音指令" })).toBeTruthy();
});
