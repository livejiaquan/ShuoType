// 首頁日期一律寫成「2026年7月14日」：日曆格子、下方讀數、統計說明共用。
const parts = (iso: string) => iso.split("-").map((part) => Number(part));

/** "2026-07-14" → "2026年7月14日" */
export function dayText(iso: string): string {
  const [year, month, day] = parts(iso);
  return `${year}年${month}月${day}日`;
}

/** "2026-07-14" → "2026年7月" */
export function monthText(iso: string): string {
  const [year, month] = parts(iso);
  return `${year}年${month}月`;
}
