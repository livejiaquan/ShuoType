import { useEffect, useState } from "react";

/** 視窗寬度等媒體條件；不支援 matchMedia 的環境（測試）一律回 false。 */
export function useMediaMatch(query: string): boolean {
  const read = () => typeof window !== "undefined" && Boolean(window.matchMedia?.(query).matches);
  const [matches, setMatches] = useState(read);
  useEffect(() => {
    const list = window.matchMedia?.(query);
    if (!list) return;
    const update = () => setMatches(list.matches);
    update();
    list.addEventListener("change", update);
    return () => list.removeEventListener("change", update);
  }, [query]);
  return matches;
}
