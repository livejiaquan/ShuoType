import { cleanup, render } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { Hotkey } from "./ui";
afterEach(cleanup);

it("symbol keycaps show the full key names on hover; word keycaps need no tooltip", () => {
  const { container, rerender } = render(<Hotkey combo="Ctrl+Opt+T" symbols />);
  const keys = container.querySelector(".hotkey-keys")!;
  expect(keys.textContent).toBe("⌃⌥T");
  expect(keys.getAttribute("title")).toBe("Control + Option + T");
  rerender(<Hotkey combo="Ctrl+Opt+T" />);
  expect(container.querySelector(".hotkey-keys")!.getAttribute("title")).toBeNull();
});
