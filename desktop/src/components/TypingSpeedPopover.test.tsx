import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import TypingSpeedPopover from "./TypingSpeedPopover";
const invoke = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({invoke}));
afterEach(() => { cleanup(); invoke.mockReset(); });
it("validates speed, saves once on Enter or blur, and returns focus on Escape", async () => {
  invoke.mockResolvedValue(null); const saved = vi.fn();
  render(<TypingSpeedPopover value={40} onSaved={saved} />);
  const trigger = screen.getByRole("button", {name:"節省時間怎麼算與打字速度"}); fireEvent.click(trigger);
  const field = screen.getByLabelText("打字速度（字／分）");
  expect(field.getAttribute("type")).toBe("text"); expect(document.activeElement).toBe(field);
  for (const value of ["", "0", "0.5", "1001", "abc"]) {
    fireEvent.change(field,{target:{value}}); fireEvent.keyDown(field,{key:"Enter"});
    expect(screen.getByRole("alert").textContent).toContain("1–1000");
  }
  expect(invoke).not.toHaveBeenCalled();
  // Enter 等同「完成」：存好就關閉並把焦點還給 ⓘ；同時發生的失焦不會重送。
  fireEvent.change(field,{target:{value:"80"}}); fireEvent.keyDown(field,{key:"Enter"}); fireEvent.blur(field);
  await waitFor(() => expect(saved).toHaveBeenCalledWith(80)); expect(invoke.mock.calls).toHaveLength(1);
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull()); expect(document.activeElement).toBe(trigger);
  fireEvent.click(trigger);
  const again = screen.getByLabelText("打字速度（字／分）");
  fireEvent.change(again,{target:{value:"1000"}}); fireEvent.blur(again);
  await waitFor(() => expect(saved).toHaveBeenCalledWith(1000));
  expect(screen.getByRole("dialog")).toBeTruthy();
  fireEvent.keyDown(again,{key:"Escape"}); expect(screen.queryByRole("dialog")).toBeNull(); expect(document.activeElement).toBe(trigger);
});
it("saves and closes with the Done button; Escape cancels an unsaved edit", async () => {
  invoke.mockResolvedValue(null); const saved = vi.fn();
  render(<TypingSpeedPopover value={40} onSaved={saved} />);
  const trigger = screen.getByRole("button", {name:"節省時間怎麼算與打字速度"});
  fireEvent.click(trigger);
  fireEvent.change(screen.getByLabelText("打字速度（字／分）"), {target:{value:"55"}});
  fireEvent.keyDown(screen.getByLabelText("打字速度（字／分）"), {key:"Escape"});
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(invoke).not.toHaveBeenCalled();
  fireEvent.click(trigger);
  expect((screen.getByLabelText("打字速度（字／分）") as HTMLInputElement).value).toBe("40");
  fireEvent.change(screen.getByLabelText("打字速度（字／分）"), {target:{value:"60"}});
  fireEvent.click(screen.getByRole("button", {name:"完成"}));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(saved).toHaveBeenCalledWith(60);
  expect(document.activeElement).toBe(trigger);
});
it("keeps the popover open when Done fails to save", async () => {
  invoke.mockRejectedValue(Error("failed"));
  render(<TypingSpeedPopover value={40} onSaved={vi.fn()} />);
  fireEvent.click(screen.getByRole("button", {name:"節省時間怎麼算與打字速度"}));
  fireEvent.change(screen.getByLabelText("打字速度（字／分）"), {target:{value:"70"}});
  fireEvent.click(screen.getByRole("button", {name:"完成"}));
  expect((await screen.findByRole("alert")).textContent).toContain("無法儲存");
  expect(screen.getByRole("dialog")).toBeTruthy();
});
it("reports failed writes and allows retry", async () => {
  invoke.mockRejectedValueOnce(Error("failed")).mockResolvedValue(null); const saved=vi.fn();
  render(<TypingSpeedPopover value={40} onSaved={saved} />); fireEvent.click(screen.getByRole("button", {name:"節省時間怎麼算與打字速度"}));
  const field=screen.getByLabelText("打字速度（字／分）"); fireEvent.change(field,{target:{value:"1"}}); fireEvent.blur(field);
  await screen.findByRole("alert"); expect(saved).not.toHaveBeenCalled();
  fireEvent.keyDown(field,{key:"Enter"}); await waitFor(() => expect(saved).toHaveBeenCalledWith(1));
});
it("keeps the popover open with the error when saving on an outside click fails", async () => {
  invoke.mockRejectedValueOnce(Error("failed")).mockResolvedValue(null); const saved = vi.fn();
  render(<><TypingSpeedPopover value={40} onSaved={saved} /><p>外面</p></>);
  fireEvent.click(screen.getByRole("button", {name:"節省時間怎麼算與打字速度"}));
  fireEvent.change(screen.getByLabelText("打字速度（字／分）"), {target:{value:"90"}});
  fireEvent.pointerDown(screen.getByText("外面"));
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.getByRole("dialog")).toBeTruthy();
  expect(saved).not.toHaveBeenCalled();
  fireEvent.pointerDown(screen.getByText("外面"));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(saved).toHaveBeenCalledWith(90);
});
it("closes on an outside click without saving when nothing changed", async () => {
  invoke.mockResolvedValue(null);
  render(<><TypingSpeedPopover value={40} onSaved={vi.fn()} /><p>外面</p></>);
  fireEvent.click(screen.getByRole("button", {name:"節省時間怎麼算與打字速度"}));
  fireEvent.pointerDown(screen.getByText("外面"));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(invoke).not.toHaveBeenCalled();
});
