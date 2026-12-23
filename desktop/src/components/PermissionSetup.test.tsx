import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Status } from "../types";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import PermissionSetup from "./PermissionSetup";
afterEach(cleanup);
beforeEach(() => { invoke.mockReset(); invoke.mockImplementation(async (cmd) => cmd === "get_permission_diagnostics" ? { app_path: "/Applications/ShuoType.app", bundle_id: "io.github.livejiaquan.shuotype", ad_hoc: true } : false); });
const status = { accessibility: false, hotkey_active: true, dictation_state: "idle" } as Status;
it("does not mistake a running hotkey listener for current permission", async () => {
  render(<PermissionSetup status={status} refresh={vi.fn()} />);
  expect(screen.getByText("目前 App 尚未獲授權")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "重新檢查" }));
  await waitFor(() => expect(screen.getByRole("status").textContent).toContain("仍未獲授權"));
  expect(invoke).not.toHaveBeenCalledWith("reset_accessibility");
});
it("explains the current app and requires a separate reset confirmation", async () => {
  render(<PermissionSetup status={status} refresh={vi.fn()} />);
  await screen.findByText("/Applications/ShuoType.app");
  fireEvent.click(screen.getByText("已勾選，還是不能用？"));
  fireEvent.click(screen.getByRole("button", { name: "清除 ShuoType 的舊授權…" }));
  expect(invoke).not.toHaveBeenCalledWith("reset_accessibility");
  fireEvent.click(screen.getByRole("button", { name: "清除" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("reset_accessibility"));
});
const granted = { accessibility: true, hotkey_active: false, dictation_state: "idle" } as Status;
const retries = () => invoke.mock.calls.filter(([command]) => command === "retry_hotkey").length;
it("enables the hotkey by itself as soon as accessibility is granted", async () => {
  let finish!: (value: boolean) => void;
  invoke.mockImplementation((cmd) => cmd === "retry_hotkey" ? new Promise((resolve) => { finish = resolve; }) : Promise.resolve(null));
  const { rerender } = render(<PermissionSetup status={{ ...status, hotkey_active: false }} refresh={vi.fn()} />);
  expect(retries()).toBe(0);
  rerender(<PermissionSetup status={granted} refresh={vi.fn()} />);
  await waitFor(() => expect(retries()).toBe(1));
  expect(screen.getByText("已授權，正在開啟快捷鍵")).toBeTruthy();
  expect(screen.getByText("ShuoType 已收到授權，正在自動開啟快捷鍵…")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "重新檢查" })).toBeNull();
  expect(screen.queryByText("已勾選，還是不能用？")).toBeNull();
  finish(true);
  rerender(<PermissionSetup status={{ ...granted, hotkey_active: true }} refresh={vi.fn()} />);
  // 完成時不另放「已就緒」膠囊，只是提示與按鈕都收起來。
  await waitFor(() => expect(screen.queryByText("已授權，正在開啟快捷鍵")).toBeNull());
  expect(document.querySelector(".pill")).toBeNull();
  expect(screen.queryByRole("button", { name: "打開系統設定" })).toBeNull();
  expect(retries()).toBe(1);
});
it("tries only once and falls back to the manual recheck and repair steps", async () => {
  const refresh = vi.fn();
  invoke.mockImplementation(async (cmd) => { if (cmd === "retry_hotkey") throw new Error("無法啟用快捷鍵"); return null; });
  const { rerender } = render(<PermissionSetup status={granted} refresh={refresh} />);
  expect(await screen.findByRole("alert")).toBeTruthy();
  await screen.findByRole("button", { name: "重新檢查" });
  expect(screen.getByText("已授權，快捷鍵未開啟")).toBeTruthy();
  expect(screen.getByText(/快捷鍵沒有自動開啟/)).toBeTruthy();
  expect(screen.getByText("已勾選，還是不能用？")).toBeTruthy();
  rerender(<PermissionSetup status={{ ...granted }} refresh={refresh} />);
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(retries()).toBe(1);
  fireEvent.click(screen.getByRole("button", { name: "重新檢查" }));
  await waitFor(() => expect(retries()).toBe(2));
});
it("waits for an active dictation to finish before trying", async () => {
  const { rerender } = render(<PermissionSetup status={{ ...granted, dictation_state: "processing" }} refresh={vi.fn()} />);
  await screen.findByText("已授權，正在開啟快捷鍵");
  expect(retries()).toBe(0);
  rerender(<PermissionSetup status={granted} refresh={vi.fn()} />);
  await waitFor(() => expect(retries()).toBe(1));
});
