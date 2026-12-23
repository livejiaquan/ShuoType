import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => null) }));
import MicrophoneRow from "./MicrophoneRow";
import type { MicLevel, MicrophonesView, Status } from "../types";
afterEach(cleanup);
const mic = { active: false, level: 0, generation: 0, passed: false, timed_out: false } satisfies MicLevel;
const view = (over: Partial<MicrophonesView>): MicrophonesView => ({ ranking: ["auto"], devices: [{ name: "Rode NT-USB", kind: "usb", ambiguous: false }], current_item: "auto", current_device: "Rode NT-USB", ...over });
const mount = (microphones: MicrophonesView) => render(<MicrophoneRow status={{ microphones, input_devices: [], dictation_state: "idle" } as unknown as Status} mic={mic} onChanged={vi.fn()} />);

it("puts the current microphone on the right, next to 更改…, without a description line", () => {
  const { container } = mount(view({}));
  const value = container.querySelector(".mic-row-value");
  expect(value?.textContent).toBe("自動（目前：Rode NT-USB）更改…");
  expect(container.querySelector(".row-sub")).toBeNull();
});
it("keeps the warning in the description and names the device actually used on the right", () => {
  const { container } = mount(view({ ranking: ["DJI Mic 2", "auto"] }));
  expect(screen.getByText("DJI Mic 2 未連接，改用 Rode NT-USB").className).toContain("warn");
  expect(container.querySelector(".mic-row-current")?.textContent).toBe("Rode NT-USB");
});
