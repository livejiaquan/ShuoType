export interface DiffPart { kind: "equal" | "delete" | "insert"; text: string }

// CJK 逐字、英文逐詞；空白與標點也保留，複製時不改原文。
function tokens(text: string): string[] {
  return text.match(/[\p{Script=Latin}\p{N}_]+(?:['’-][\p{Script=Latin}\p{N}_]+)*|\s+|[^\s]/gu) ?? [];
}

export function textDiff(raw: string, final: string): DiffPart[] {
  const a = tokens(raw), b = tokens(final);
  const result: DiffPart[] = [];
  const add = (kind: DiffPart["kind"], text: string) => {
    if (!text) return;
    const last = result[result.length - 1];
    if (last?.kind === kind) last.text += text;
    else result.push({ kind, text });
  };
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let endA = a.length, endB = b.length;
  while (endA > start && endB > start && a[endA - 1] === b[endB - 1]) { endA--; endB--; }
  add("equal", a.slice(0, start).join(""));
  const n = endA - start, m = endB - start;
  // 超長紀錄用共用首尾與整段替換，避免讓 History 配置無界矩陣。
  if ((n + 1) * (m + 1) > 2_000_000) {
    add("delete", a.slice(start, endA).join(""));
    add("insert", b.slice(start, endB).join(""));
  } else {
    const width = m + 1;
    const lcs = new Uint32Array((n + 1) * width);
    for (let i = n - 1; i >= 0; i--) {
      for (let j = m - 1; j >= 0; j--) {
        lcs[i * width + j] = a[start + i] === b[start + j]
          ? 1 + lcs[(i + 1) * width + j + 1]
          : Math.max(lcs[(i + 1) * width + j], lcs[i * width + j + 1]);
      }
    }
    let i = 0, j = 0;
    while (i < n || j < m) {
      if (i < n && j < m && a[start + i] === b[start + j]) { add("equal", a[start + i++]); j++; }
      else if (i < n && (j === m || lcs[(i + 1) * width + j] >= lcs[i * width + j + 1])) add("delete", a[start + i++]);
      else add("insert", b[start + j++]);
    }
  }
  add("equal", a.slice(endA).join(""));
  return result;
}
