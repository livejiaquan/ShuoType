import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import Toast from "./Toast";
afterEach(() => { cleanup(); document.body.innerHTML = ""; });

it("renders inside the open dialog so a modal does not cover it", () => {
  const dialog = document.createElement("dialog");
  dialog.setAttribute("open", "");
  document.body.append(dialog);
  render(<Toast text="已複製" />);
  expect(dialog.contains(screen.getByRole("status"))).toBe(true);
});

it("renders in the page when no dialog is open", () => {
  const closed = document.createElement("dialog");
  document.body.append(closed);
  render(<Toast text="已複製" />);
  expect(closed.contains(screen.getByRole("status"))).toBe(false);
  expect(screen.getByRole("status").textContent).toBe("已複製");
});
