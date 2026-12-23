import type { MicrophoneDevice, MicrophonesView } from "./types";

/** 排名裡的「自動」項目（後端 `microphone_ranking::AUTO`）。 */
export const AUTO = "auto";

/** 虛擬／聚合裝置（會議軟體、錄音軟體建立的）：收在「其他裝置」，自動也不會選。 */
export function isOtherDevice(device: MicrophoneDevice): boolean {
  return device.kind === "virtual" || device.kind === "aggregate";
}

/** 排名項目的顯示名稱。 */
export function itemName(item: string): string {
  return item === AUTO ? "自動" : item;
}

/**
 * 設定頁「麥克風」第二行：
 * - 排第一的是自動 →「自動（目前：X）」
 * - 排第一的裝置接著 → 裝置名
 * - 排第一的裝置沒接上（或分不出同名裝置）→「X 未連接，改用 Y」，唯一的警示狀態
 */
export function microphoneSummary(mics: MicrophonesView | undefined): { text: string; warn: boolean } {
  if (!mics) return { text: "", warn: false };
  const first = mics.ranking[0] ?? AUTO;
  const actual = mics.current_device ?? "系統預設";
  if (first === AUTO) return { text: `自動（目前：${actual}）`, warn: false };
  if (mics.current_item === first) return { text: first, warn: false };
  const duplicate = mics.devices.some((device) => device.name === first && device.ambiguous);
  return { text: `${first} ${duplicate ? "有同名裝置" : "未連接"}，改用 ${actual}`, warn: true };
}

/** 依排名先後排列已連接的裝置；沒排名的照系統列舉順序接在後面。 */
export function sortByRanking(devices: MicrophoneDevice[], ranking: string[]): MicrophoneDevice[] {
  const rank = (name: string) => {
    const index = ranking.indexOf(name);
    return index < 0 ? ranking.length : index;
  };
  return devices.map((device, index) => ({ device, index }))
    .sort((a, b) => rank(a.device.name) - rank(b.device.name) || a.index - b.index)
    .map(({ device }) => device);
}
