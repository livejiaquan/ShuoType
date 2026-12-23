import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
const handlers = vi.hoisted(() => new Map<string, (event: { payload: unknown }) => void>());
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async (name: string, handler: (event: { payload: unknown }) => void) => { handlers.set(name, handler); return () => handlers.delete(name); }) }));
import UpdateBanner from "./UpdateBanner";
import { failureActions, installLabel, resetInstall } from "../updateInstall";

afterEach(() => { cleanup(); invoke.mockReset(); handlers.clear(); act(() => resetInstall()); });
const update = (patch: Record<string, unknown> = {}) => ({ current: "0.1.0", latest: "0.2.0", newer: true, skipped: false, enabled: true, can_install: true, error: null, ...patch });
const emit = (payload: unknown) => act(() => handlers.get("update-install")?.({ payload }));

it("opens the download page in builds without in-app update", () => {
  invoke.mockResolvedValue(null);
  const onSkip = vi.fn();
  render(<UpdateBanner update={update({ can_install: false })} onSkip={onSkip} />);
  expect(screen.queryByRole("button", { name: "更新並重新啟動" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "下載" }));
  expect(invoke).toHaveBeenCalledWith("open_release_page");
  fireEvent.click(screen.getByRole("button", { name: "略過這版" }));
  expect(onSkip).toHaveBeenCalled();
});

it("downloads only after the button is pressed, then follows the backend progress until restart", async () => {
  let finish: () => void = () => {};
  invoke.mockImplementation((command) => command === "install_update" ? new Promise<void>((resolve) => { finish = resolve; }) : Promise.resolve(null));
  render(<UpdateBanner update={update()} onSkip={vi.fn()} />);
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "更新並重新啟動" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("install_update"));
  expect(screen.getByRole("status").textContent).toBe("正在更新到 ShuoType 0.2.0：準備下載…");
  // 更新進行中不能再按一次，也不能略過。
  expect(screen.queryByRole("button")).toBeNull();
  emit({ phase: "downloading", downloaded: 420, total: 1000 });
  expect(screen.getByRole("status").textContent).toContain("下載中 42%");
  emit({ phase: "installing" });
  expect(screen.getByRole("status").textContent).toContain("安裝中…");
  emit({ phase: "waiting" });
  expect(screen.getByRole("status").textContent).toContain("聽寫結束後重新啟動");
  await act(async () => { finish(); });
  expect(screen.getByRole("status").textContent).toContain("重新啟動中…");
});

it("says what went wrong and offers a retry or the download page", async () => {
  invoke.mockImplementation(async (command) => {
    if (command === "install_update") throw { code: "network", message: "連不上 GitHub，或下載中斷。" };
    return null;
  });
  render(<UpdateBanner update={update()} onSkip={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "更新並重新啟動" }));
  expect((await screen.findByRole("alert")).textContent).toContain("連不上 GitHub");
  fireEvent.click(screen.getByRole("button", { name: "到下載頁" }));
  expect(invoke).toHaveBeenCalledWith("open_release_page");
  fireEvent.click(screen.getByRole("button", { name: "再試一次" }));
  await waitFor(() => expect(invoke.mock.calls.filter(([command]) => command === "install_update")).toHaveLength(2));
});

it("does not offer the download page while dictation is running, and can be dismissed when the app must be moved first", async () => {
  invoke.mockRejectedValueOnce({ code: "busy", message: "聽寫進行中，結束後再更新。" });
  const { unmount } = render(<UpdateBanner update={update()} onSkip={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "更新並重新啟動" }));
  expect((await screen.findByRole("alert")).textContent).toContain("聽寫進行中");
  expect(screen.queryByRole("button", { name: "到下載頁" })).toBeNull();
  expect(screen.getByRole("button", { name: "再試一次" })).toBeTruthy();
  unmount();
  act(() => resetInstall());
  invoke.mockRejectedValueOnce({ code: "location", message: "請先結束 ShuoType，把它拖進「應用程式」資料夾，再從那裡打開後更新。" });
  render(<UpdateBanner update={update()} onSkip={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", { name: "更新並重新啟動" }));
  expect((await screen.findByRole("alert")).textContent).toContain("應用程式");
  expect(screen.queryByRole("button", { name: "再試一次" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "知道了" }));
  expect(screen.getByRole("button", { name: "更新並重新啟動" })).toBeTruthy();
});

it("labels progress without a total size in megabytes and never above 100%", () => {
  expect(installLabel({ phase: "downloading", downloaded: 3 * 1024 * 1024, total: null })).toBe("下載中 3.0 MB");
  expect(installLabel({ phase: "downloading", downloaded: 2000, total: 1000 })).toBe("下載中 100%");
  expect(failureActions("signature")).toEqual({ retry: false, downloadPage: true });
  expect(failureActions("anything-new")).toEqual({ retry: false, downloadPage: true });
});
