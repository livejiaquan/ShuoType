import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({invoke}));
import EditLearning from "./EditLearning";
afterEach(() => { cleanup(); vi.useRealTimers(); invoke.mockReset(); });
it("requires explicit opt-in, shows only the toggle and keeps saved state on failure", async () => {
  invoke.mockImplementation(async (cmd) => { if (cmd === "get_edit_learning") return {enabled:false,terms:[{term:"Claude"}]}; throw Error("disk full"); });
  render(<EditLearning />);
  const enable=await screen.findByRole("switch",{name:"從你的修正學習"});
  await waitFor(() => expect((enable as HTMLInputElement).disabled).toBe(false));
  expect(invoke).not.toHaveBeenCalledWith("set_edit_learning",expect.anything());
  expect(screen.queryByText("Claude")).toBeNull(); fireEvent.click(enable);
  await screen.findByRole("alert"); expect((enable as HTMLInputElement).checked).toBe(false);
});
it("focuses the dictionary entry target and toggles both ways", async () => {
  let enabled=false; invoke.mockImplementation(async (cmd,args) => { if(cmd === "set_edit_learning") enabled=args.enabled; return {enabled,terms:[]}; });
  const handled=vi.fn(); render(<EditLearning focusRequested onFocusHandled={handled} />);
  const toggle=await screen.findByRole("switch",{name:"從你的修正學習"});
  await waitFor(() => expect(handled).toHaveBeenCalled()); expect(document.activeElement).toBe(toggle);
  fireEvent.click(toggle); await waitFor(() => expect((toggle as HTMLInputElement).checked).toBe(true));
  fireEvent.click(toggle); await waitFor(() => expect((toggle as HTMLInputElement).checked).toBe(false));
});

it("keeps save errors until an explicit retry", async () => {
  vi.useFakeTimers();
  invoke.mockImplementation(async (cmd) => {
    if (cmd === "get_edit_learning") return { enabled: false };
    throw Error("disk full");
  });
  render(<EditLearning />);
  await act(async () => {});
  await act(async () => { fireEvent.click(screen.getByRole("switch")); });
  expect(screen.getByRole("alert").textContent).toContain("變更未能儲存");
  await act(async () => { await vi.advanceTimersByTimeAsync(9000); });
  expect(screen.getByRole("alert").textContent).toContain("變更未能儲存");
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "重試" })); });
  expect(screen.queryByRole("alert")).toBeNull();
});

it("reads the setting once on open and does not poll", async () => {
  vi.useFakeTimers();
  invoke.mockResolvedValue({ enabled: true });
  render(<EditLearning />);
  await act(async () => {});
  await act(async () => { await vi.advanceTimersByTimeAsync(30000); });
  expect(invoke.mock.calls.filter(([cmd]) => cmd === "get_edit_learning")).toHaveLength(1);
});
