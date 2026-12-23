import { useEffect, useState } from "react";

export const textSizes = [100, 115, 130, 150, 200];
// CSS uses 14px as the 100% base; keep the existing user-selected multipliers.
export function useTextSize() {
  const [size, setSize] = useState(() => {
    try { const saved = Number(localStorage.getItem("shuotype.textSize")); return textSizes.includes(saved) ? saved : 100; }
    catch { return 100; }
  });
  useEffect(() => {
    document.documentElement.dataset.largeText = String(size >= 150);
    document.documentElement.style.setProperty("--text-scale", String(size / 100));
    try { localStorage.setItem("shuotype.textSize", String(size)); } catch { /* Optional appearance preference. */ }
  }, [size]);
  useEffect(() => {
    const sync = (event: StorageEvent) => {
      if (event.key === "shuotype.textSize") { const next = Number(event.newValue); if (textSizes.includes(next)) setSize(next); }
    };
    window.addEventListener("storage", sync);
    return () => window.removeEventListener("storage", sync);
  }, []);
  return [size, setSize] as const;
}
