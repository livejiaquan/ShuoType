import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, it, vi } from "vitest";
import HotkeyPresetMenu from "./HotkeyPresetMenu";
afterEach(cleanup);
it("opens, selects by keyboard, closes and restores focus", async () => {
  const user = userEvent.setup(); const save = vi.fn(async () => {});
  render(<HotkeyPresetMenu label="聽寫" presets={[{label:"Fn",value:"Fn"}]} disabled={false} onSelect={save} />);
  const trigger = screen.getByRole("button", {name:"聽寫快捷鍵預設"});
  trigger.focus(); await user.keyboard("{Enter}");
  expect(trigger.getAttribute("aria-expanded")).toBe("true");
  await user.tab(); expect(document.activeElement).toBe(screen.getByRole("menuitem"));
  await user.keyboard("{Enter}");
  await waitFor(() => expect(save).toHaveBeenCalledWith("Fn"));
  expect(screen.queryByRole("menu")).toBeNull(); expect(document.activeElement).toBe(trigger);
});
it("Escape stays inside the menu; outside click and Tab away close it", async () => {
  const outer = vi.fn(); const user = userEvent.setup();
  render(<div onKeyDown={outer}><HotkeyPresetMenu label="聽寫" presets={[{label:"Fn",value:"Fn"}]} disabled={false} onSelect={vi.fn(async () => {})} /><button>外面</button></div>);
  const trigger = screen.getByRole("button", {name:"聽寫快捷鍵預設"});
  fireEvent.click(trigger); fireEvent.keyDown(screen.getByRole("menu"),{key:"Escape"});
  expect(outer).not.toHaveBeenCalled(); expect(document.activeElement).toBe(trigger);
  fireEvent.click(trigger); fireEvent.pointerDown(screen.getByText("外面")); expect(screen.queryByRole("menu")).toBeNull();
  trigger.focus(); await user.keyboard("{Enter}"); await user.tab(); await user.tab(); expect(screen.queryByRole("menu")).toBeNull();
});
