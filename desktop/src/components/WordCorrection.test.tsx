import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import WordCorrection from "./WordCorrection";
afterEach(cleanup);
beforeEach(() => { invoke.mockReset(); });
it("stays hidden until words are selected", () => {
  const { container } = render(<WordCorrection text="今天用克拉洛寫信" />);
  expect(container.innerHTML).toBe("");
});
it("only saves a confirmed word present in the result", async () => {
  invoke.mockResolvedValue(null);
  render(<WordCorrection text="今天用克拉洛寫信" selection="不在原文" />);
  fireEvent.click(screen.getByRole("button", { name: "記住正確用語…" }));
  expect((screen.getByLabelText("常被聽成") as HTMLInputElement).value).toBe("不在原文");
  fireEvent.change(screen.getByLabelText("應該是"), { target: { value: "ShuoType" } });
  expect((screen.getByRole("button", { name: "儲存" }) as HTMLButtonElement).disabled).toBe(true);
  expect(screen.getByText("要填這段文字裡出現的詞。")).toBeTruthy();
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.change(screen.getByLabelText("常被聽成"), { target: { value: "克拉洛" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await screen.findByRole("status");
  expect(invoke).toHaveBeenCalledExactlyOnceWith("add_dictionary_entry", { from: "克拉洛", to: "ShuoType" });
});
it("preserves the correction after a failed save", async () => {
  invoke.mockRejectedValue(new Error("儲存失敗"));
  render(<WordCorrection text="克拉洛" selection="克拉洛" />);
  fireEvent.click(screen.getByRole("button", { name: "記住正確用語…" }));
  fireEvent.change(screen.getByLabelText("應該是"), { target: { value: "ShuoType" } });
  fireEvent.click(screen.getByRole("button", { name: "儲存" }));
  await screen.findByRole("alert");
  expect((screen.getByLabelText("應該是") as HTMLInputElement).value).toBe("ShuoType");
});
it("closes the form with Escape without saving", () => {
  render(<WordCorrection text="克拉洛" selection="克拉洛" />);
  fireEvent.click(screen.getByRole("button", { name: "記住正確用語…" }));
  fireEvent.keyDown(screen.getByLabelText("應該是"), { key: "Escape" });
  expect(screen.queryByRole("form")).toBeNull();
  expect(screen.queryByLabelText("應該是")).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
});
