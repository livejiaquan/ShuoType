export const ACTION_DEFAULTS = { hotkey: "Fn", paste_last_hotkey: "Ctrl+Cmd+V", revert_raw_hotkey: "Ctrl+Cmd+Z", rewrite_hotkey: "Ctrl+Option+Space", translate_hotkey: "Ctrl+Option+T" };
export type HotkeyAction = keyof typeof ACTION_DEFAULTS;

function normalized(combo: string): string {
  const aliases: Record<string, string> = { control: "ctrl", command: "cmd", meta: "cmd", super: "cmd", option: "opt", alt: "opt", esc: "escape" };
  return combo.trim().toLowerCase().split("+").map((key) => aliases[key.trim()] ?? key.trim()).sort().join("+");
}

/** 兩個組合是否同一組鍵（不分大小寫、順序與別名）。 */
export function sameCombo(a: string, b: string): boolean {
  return normalized(a) === normalized(b);
}

/** 主聽寫鍵是單按 Fn（🌐）：需請使用者關掉 macOS 的 🌐 鍵動作。 */
export function isFnOnly(combo: string | undefined): boolean {
  return normalized(combo ?? "") === "fn";
}

export function hotkeyConflict(combos: Partial<Record<HotkeyAction, string>>): boolean {
  const keys = Object.values(combos).filter((combo): combo is string => Boolean(combo?.trim())).map(normalized);
  const fnMain = normalized(combos.hotkey ?? "") === "fn";
  return keys.includes("escape") || keys.includes("cmd+v") || new Set(keys).size !== keys.length ||
    (fnMain && Object.entries(combos).some(([action, combo]) => action !== "hotkey" && normalized(combo ?? "").startsWith("fn+")));
}
