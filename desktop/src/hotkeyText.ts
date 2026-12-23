// 快捷鍵符號：鍵帽元件與說明文字共用。
export const KEY_SYMBOLS: Record<string, string> = {
  opt: "⌥",
  option: "⌥",
  alt: "⌥",
  optright: "右⌥",
  optleft: "左⌥",
  shift: "⇧",
  cmd: "⌘",
  command: "⌘",
  cmdright: "右⌘",
  cmdleft: "左⌘",
  ctrl: "⌃",
  control: "⌃",
  fn: "fn",
  space: "␣",
};

/** 純文字快捷鍵（例：⌃⌘Z），用在說明文字裡，避免鍵帽撐開行高。 */
export function hotkeyText(combo: string): string {
  return combo.split("+").map((p) => p.trim()).filter(Boolean).map((p) => KEY_SYMBOLS[p.toLowerCase()] ?? p.toUpperCase()).join("");
}

// 鍵帽上的鍵名：用英文全名（Option、Control…），比符號好認。
const KEY_NAMES: Record<string, string> = {
  opt: "Option",
  option: "Option",
  alt: "Option",
  optright: "Right Option",
  optleft: "Left Option",
  shift: "Shift",
  cmd: "Command",
  command: "Command",
  cmdright: "Right Command",
  cmdleft: "Left Command",
  ctrl: "Control",
  control: "Control",
  fn: "Fn",
  space: "Space",
  esc: "Esc",
  escape: "Esc",
  enter: "Enter",
  return: "Return",
  tab: "Tab",
};

export function keyName(part: string): string {
  return KEY_NAMES[part.toLowerCase()] ?? part.toUpperCase();
}

// 窄欄鍵帽：修飾鍵用 Mac 標準符號，其餘沿用鍵名（Space 寫成字，不用 ␣；Esc…）。
export function keySymbol(part: string): string {
  const key = part.toLowerCase();
  return key === "space" ? keyName(part) : KEY_SYMBOLS[key] ?? keyName(part);
}
