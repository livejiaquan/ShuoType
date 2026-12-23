import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
import useHistoryRecordings from "./useHistoryRecordings";
afterEach(() => { cleanup(); vi.restoreAllMocks(); invoke.mockReset(); });

it("skips the 30-second poll while hidden and reloads once when visible again", async () => {
  let visibility: DocumentVisibilityState = "visible";
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() => visibility);
  let poll: () => void = () => undefined;
  const originalInterval = window.setInterval.bind(window);
  vi.spyOn(window, "setInterval").mockImplementation((handler, delay, ...args) => {
    if (delay !== 30_000) return originalInterval(handler, delay, ...args) as unknown as ReturnType<typeof window.setInterval>;
    poll = handler as () => void;
    return 456 as unknown as ReturnType<typeof window.setInterval>;
  });
  invoke.mockResolvedValue({ entries: [], history_enabled: true, provider: "local", running_id: null });
  const loads = () => invoke.mock.calls.filter(([command]) => command === "get_recordings").length;
  renderHook(() => useHistoryRecordings(() => undefined));
  await waitFor(() => expect(loads()).toBe(1));

  visibility = "hidden";
  await act(async () => { poll(); document.dispatchEvent(new Event("visibilitychange")); });
  expect(loads()).toBe(1);

  visibility = "visible";
  await act(async () => { document.dispatchEvent(new Event("visibilitychange")); });
  expect(loads()).toBe(2);
  await act(async () => { poll(); });
  expect(loads()).toBe(3);
});
