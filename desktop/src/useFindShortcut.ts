import { useEffect, useRef } from "react";

/** ⌘F：開啟並聚焦本頁搜尋。只認 ⌘（Ctrl+F 在 macOS 文字欄位是游標右移，不能吃掉）；
 *  有對話框（設定、新增詞、清除確認）開著，或本頁目前不能搜尋（例如字典選取中）時不攔，按鍵照常傳下去。 */
export function useFindShortcut(open: () => void, enabled = true) {
  const latest = useRef({ open, enabled });
  useEffect(() => { latest.current = { open, enabled }; });
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      // 非拉丁輸入法下 event.key 可能不是 "f"，以實體鍵位 KeyF 備援。
      const isF = event.key.toLowerCase() === "f" || event.code === "KeyF";
      if (!event.metaKey || event.ctrlKey || event.altKey || event.shiftKey || !isF) return;
      if (!latest.current.enabled) return;
      if (document.querySelector('dialog[open], [role="alertdialog"]')) return;
      event.preventDefault();
      latest.current.open();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
}
