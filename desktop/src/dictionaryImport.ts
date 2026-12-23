import type { DictEntry } from "./types";

export type ImportItem = { kind: "vocabulary"; term: string } | ({ kind: "replacement" } & DictEntry);
/** 略過原因以 key 表達；顯示文字查 IMPORT_SKIP_REASON_TEXT。 */
export type ImportSkipReason = "duplicate" | "conflict" | "invalid" | "too_long" | "over_limit";
export const IMPORT_SKIP_REASON_TEXT: Record<ImportSkipReason, string> = {
  duplicate: "重複",
  conflict: "替換衝突",
  invalid: "格式不符",
  too_long: "太長",
  over_limit: "超過上限",
};
export interface ImportPreview {
  items: ImportItem[];
  skipped: { line: string; reason: ImportSkipReason }[];
}

export const IMPORT_LIMIT = 500;
export const VOCABULARY_LIMIT = 1000;
const TERM_LENGTH_LIMIT = 200;

// Parse one physical line. Delimiters inside quotes are literal; doubled quotes escape a quote.
function columns(line: string): string[] | null {
  const result: string[] = [];
  let field = "", quoted = false, closed = false;
  for (let i = 0; i < line.length; i++) {
    const char = line[i];
    if (quoted) {
      if (char !== '"') field += char;
      else if (line[i + 1] === '"') { field += '"'; i++; }
      else { quoted = false; closed = true; }
    } else if (char === "," || char === "\t") {
      result.push(field.trim()); field = ""; closed = false;
    } else if (char === '"') {
      if (closed || field.trim()) return null;
      field = ""; quoted = true;
    } else {
      if (closed && char.trim()) return null;
      field += char;
    }
  }
  if (quoted) return null;
  result.push(field.trim());
  return result;
}

function isHeader(fields: string[]): boolean {
  const header = fields.map((field) => field.toLowerCase());
  return (header.length === 1 && ["term", "word", "詞", "詞彙", "單字"].includes(header[0]))
    || (header.length === 2 && [["from", "to"], ["錯字", "正確"]].some(([from, to]) => header[0] === from && header[1] === to));
}

/** `learned`：自動學到的詞，只用來判斷重複，不計入詞彙上限。 */
export function parseDictionaryImport(text: string, terms: string[], rules: DictEntry[], learned: string[] = []): ImportPreview {
  const preview: ImportPreview = { items: [], skipped: [] };
  const words = new Set([...terms, ...learned].map((term) => term.trim()));
  const sourceKey = (source: string) => JSON.stringify([...source].filter((char) => !/\p{White_Space}/u.test(char)).map((char) => char.toLowerCase()));
  const sources = new Map(rules.map((rule) => [sourceKey(rule.from), rule.to.trim()]));
  let first = true, addedWords = 0;
  for (const line of text.replace(/^\uFEFF/, "").split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed || trimmed.startsWith("#")) continue;
    // Trim fields after splitting so edge tabs remain delimiters (and preserve empty columns).
    const fields = columns(line);
    const header = first && fields && isHeader(fields);
    first = false;
    if (header) continue;
    let reason: ImportSkipReason | undefined;
    if (!fields || fields.length > 2 || fields.some((field) => !field || [...field].some((char) => {
      const code = char.codePointAt(0)!;
      return (code < 32 && (fields.length === 1 || char !== "\t")) || (code >= 127 && code <= 159);
    }))) reason = "invalid";
    else if (fields.some((field) => [...field].length > TERM_LENGTH_LIMIT)) reason = "too_long";
    else if (fields.length === 2 && sources.has(sourceKey(fields[0])) && sources.get(sourceKey(fields[0])) !== fields[1]) reason = "conflict";
    else if (fields.length === 1 ? words.has(fields[0]) : sources.has(sourceKey(fields[0]))) reason = "duplicate";
    else if (preview.items.length >= IMPORT_LIMIT || (fields.length === 1 && terms.length + addedWords >= VOCABULARY_LIMIT)) reason = "over_limit";
    if (reason) { preview.skipped.push({ line, reason }); continue; }
    if (fields!.length === 1) {
      words.add(fields![0]); addedWords++;
      preview.items.push({ kind: "vocabulary", term: fields![0] });
    } else {
      sources.set(sourceKey(fields![0]), fields![1]);
      preview.items.push({ kind: "replacement", from: fields![0], to: fields![1] });
    }
  }
  return preview;
}
