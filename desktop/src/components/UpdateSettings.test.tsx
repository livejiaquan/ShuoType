import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));
import UpdateSettings from "./UpdateSettings";
import { resetInstall } from "../updateInstall";
afterEach(() => { cleanup(); invoke.mockReset(); act(() => resetInstall()); });
const view = (patch: Record<string, unknown> = {}) => ({ current: "0.1.0", latest: "0.1.0", newer: false, skipped: false, enabled: true, error: null, ...patch });

it("checks on demand and says when it is already the latest version", async () => {
  invoke.mockImplementation(async (command) => command === "check_for_update" ? view() : null);
  render(<UpdateSettings version="0.1.0" />);
  fireEvent.click(await screen.findByRole("button", { name: "檢查更新" }));
  expect(await screen.findByText("已是最新版本。")).toBeTruthy();
  expect(invoke).toHaveBeenCalledWith("check_for_update", { force: true });
});
it("offers the download when a newer version exists, and reports failures plainly", async () => {
  invoke.mockImplementation(async (command, args) => command === "check_for_update" ? (args?.force ? view({ error: "連不上 GitHub" }) : view({ latest: "0.2.0", newer: true })) : null);
  render(<UpdateSettings version="0.1.0" />);
  fireEvent.click(await screen.findByRole("button", { name: "下載新版" }));
  expect(invoke).toHaveBeenCalledWith("open_release_page");
  expect(screen.getByText("有新版 v0.2.0 可下載。")).toBeTruthy();
});
it("turns automatic checks off", async () => {
  invoke.mockImplementation(async (command) => command === "check_for_update" ? view() : null);
  render(<UpdateSettings version="0.1.0" />);
  const toggle = await screen.findByRole("switch", { name: "自動檢查更新" }) as HTMLInputElement;
  await waitFor(() => expect(toggle.disabled).toBe(false));
  fireEvent.click(toggle);
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("set_update_check_enabled", { enabled: false }));
  expect(toggle.checked).toBe(false);
});
it("puts name and version in the header and keeps the tagline when a newer version exists", async () => {
  invoke.mockImplementation(async (command) => command === "check_for_update" ? view({ latest: "0.2.0", newer: true }) : null);
  render(<UpdateSettings version="0.1.0" />);
  expect(screen.getByRole("heading", { name: "ShuoType" })).toBeTruthy();
  expect(screen.getByText("v0.1.0")).toBeTruthy();
  expect(await screen.findByText("有新版 v0.2.0 可下載。")).toBeTruthy();
  expect(screen.getByText("使用者可掌控資料去向的 macOS 聽寫工具。")).toBeTruthy();
});
it("updates inside the app when this build supports it, and points to the download page if that fails", async () => {
  invoke.mockImplementation(async (command) => {
    if (command === "check_for_update") return view({ latest: "0.2.0", newer: true, can_install: true });
    if (command === "install_update") throw { code: "signature", message: "下載的檔案沒有通過簽章驗證，已經捨棄，App 沒有變動。請到下載頁手動下載。" };
    return null;
  });
  render(<UpdateSettings version="0.1.0" />);
  expect(await screen.findByText("有新版 v0.2.0。")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "下載新版" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "更新並重新啟動" }));
  expect((await screen.findByRole("alert")).textContent).toContain("App 沒有變動");
  expect(invoke).toHaveBeenCalledWith("install_update");
  fireEvent.click(screen.getByRole("button", { name: "到下載頁" }));
  expect(invoke).toHaveBeenCalledWith("open_release_page");
});
