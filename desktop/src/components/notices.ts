/**
 * 把 THIRD_PARTY_NOTICES.md 整理成「開源授權」對話框的清單：元件 · 授權，全文收在每一項底下。
 * 只產生純文字，不轉成 HTML。
 */

export type Block = { kind: "text" | "pre"; text: string };
export type Package = { name: string; version: string; license: string };
export type NoticeEntry = { name: string; license: string; blocks: Block[]; packages?: Package[] };
export type NoticeGroup = { title: string; entries: NoticeEntry[] };

const GROUPS = ["元件", "字型", "模型（要用時才下載）", "套件", "授權全文"] as const;
type GroupTitle = typeof GROUPS[number];

/** 行內 Markdown 只留文字：連結留標題、拿掉反引號與粗體，以及給維護者看的「(unverified)」標記。 */
function plain(text: string): string {
  return text
    .replace(/\*\*\(unverified\)\*\*|\(unverified\)/g, "")
    .replace(/\[([^\]]+)\]\([^)]+\)/g, "$1")
    .replace(/`([^`]+)`/g, "$1")
    .replace(/\*\*([^*]+)\*\*/g, "$1")
    .replace(/[ \t]{2,}/g, " ")
    .trim();
}

const cells = (line: string) => line.trim().replace(/^\||\|$/g, "").split("|").map((cell) => cell.trim());
const isTableLine = (line: string) => line.trim().startsWith("|");
const isDivider = (line: string) => /^\|?\s*:?-{3,}/.test(line.trim());

/** 段落轉成一段文字；程式碼區塊與沒包起來的授權全文照原樣排；表格交給呼叫端。 */
function blocksOf(lines: string[]): Block[] {
  const blocks: Block[] = [];
  let paragraph: string[] = [];
  const flush = () => { const text = plain(paragraph.join(" ")); if (text) blocks.push({ kind: "text", text }); paragraph = []; };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]!;
    if (line.startsWith("```")) {
      flush();
      const body: string[] = [];
      for (i++; i < lines.length && !lines[i]!.startsWith("```"); i++) body.push(lines[i]!);
      blocks.push({ kind: "pre", text: body.join("\n").replace(/\s+$/, "") });
    } else if (!line.trim() || isTableLine(line)) {
      flush();
    } else if (/^\s*[-*] /.test(line)) {
      flush();
      paragraph.push(line.replace(/^\s*[-*] /, "・"));
    } else if (paragraph.length === 0 && /^MIT License$/.test(line.trim())) {
      // 改寫自 OpenTypeless 那一項的 MIT 全文沒包在程式碼區塊裡：從這行到段落結束都照原樣排。
      blocks.push({ kind: "pre", text: lines.slice(i).join("\n").trim() });
      break;
    } else {
      paragraph.push(line);
    }
  }
  flush();
  return blocks;
}

/** 判斷授權：先看附上的全文，再看說明文字裡第一個授權名稱。 */
export function detectLicense(lines: string[]): string {
  const all = lines.join("\n");
  const fenced = all.match(/```[\s\S]*?```/g)?.join("\n") ?? "";
  for (const text of [fenced, all]) {
    if (/Permission is hereby granted, free of charge/.test(text)) return "MIT";
    if (/Redistribution and use in source and binary forms/.test(text)) return /Neither the name/.test(text) ? "BSD-3-Clause" : "BSD-2-Clause";
    if (/SIL OPEN FONT LICENSE/i.test(text)) return "OFL-1.1";
    if (/Apache License\s+Version 2\.0/.test(text)) return "Apache-2.0";
  }
  return all.match(/\b(MIT|Apache-2\.0|BSD-[23]-Clause|OFL-1\.1|ISC|Zlib|MPL-2\.0)\b/)?.[1] ?? "";
}

type Section = { level: number; title: string; lines: string[] };

function sectionsOf(source: string): Section[] {
  const sections: Section[] = [];
  let current: Section = { level: 0, title: "", lines: [] };
  let fenced = false;
  for (const line of source.split("\n")) {
    if (line.startsWith("```")) fenced = !fenced;
    const heading = !fenced && /^(#{1,3}) (.+)$/.exec(line);
    if (heading) {
      sections.push(current);
      current = { level: heading[1]!.length, title: heading[2]!.trim(), lines: [] };
    } else current.lines.push(line);
  }
  sections.push(current);
  return sections;
}

/** 表格列，依表頭欄名取值。 */
function tableRows(lines: string[]): Record<string, string>[] {
  const rows: Record<string, string>[] = [];
  let header: string[] | null = null;
  for (const line of lines) {
    if (!isTableLine(line)) { header = null; continue; }
    if (isDivider(line)) continue;
    if (!header) { header = cells(line); continue; }
    const values = cells(line);
    rows.push(Object.fromEntries(header.map((name, index) => [name, values[index] ?? ""])));
  }
  return rows;
}

export function parseNotices(source: string): NoticeGroup[] {
  const groups = new Map<GroupTitle, NoticeEntry[]>(GROUPS.map((title) => [title, []]));
  const add = (group: GroupTitle, entry: NoticeEntry) => groups.get(group)!.push(entry);
  const sections = sectionsOf(source);
  let parent: Section | null = null;
  let appendix: NoticeEntry | null = null;
  sections.forEach((section, index) => {
    if (section.level <= 1) return; // 文件標題與英文開場說明不顯示。
    if (section.level === 2) {
      parent = section;
      appendix = null;
      if (/^Appendix/i.test(section.title)) {
        appendix = { name: "", license: "", blocks: [], packages: [] };
        add("套件", appendix);
      }
    }
    if (appendix) {
      // 附錄的表格（含子標題底下的）合成一項「Rust 套件／npm 套件 · N 個」，展開才看每個套件。
      for (const row of tableRows(section.lines)) {
        const name = row.Crate ?? row.Package;
        if (!name) continue;
        if (!appendix.name) appendix.name = row.Crate !== undefined ? "Rust 套件" : "npm 套件";
        appendix.packages!.push({ name: plain(name), version: plain(row["Installed version"] ?? row.Version ?? ""), license: plain(row.License ?? "") });
      }
      appendix.license = `${appendix.packages!.length} 個`;
      return;
    }
    if (/full (standard )?text/i.test(section.title)) {
      add("授權全文", { name: plain(section.title.split(" — ")[0]!), license: "", blocks: blocksOf(section.lines) });
      return;
    }
    const models = tableRows(section.lines).filter((row) => "Catalog entries" in row);
    if (models.length) {
      // 表格前的說明寫給維護者；表格後附的 Whisper 授權全文歸給第一列。
      const lastRow = section.lines.reduce((last, line, at) => isTableLine(line) ? at : last, -1);
      const after = section.lines.slice(lastRow + 1);
      models.forEach((row, rowIndex) => {
        const terms = row["Weight license and conditions"] ?? "";
        add("模型（要用時才下載）", {
          name: plain(row["Catalog entries"]!),
          license: plain(terms).split(/\.\s/)[0]!,
          blocks: [
            ...[row["Source / conversion repository"] ?? "", terms].map((text) => ({ kind: "text" as const, text: plain(text) })).filter((block) => block.text),
            ...(rowIndex === 0 ? blocksOf(after) : []),
          ],
        });
      });
      return;
    }
    // 有子標題的大段（內建原生元件、字型）只是分組，本身的說明不另外列。
    if (section.level === 2 && sections[index + 1]?.level === 3) return;
    const group: GroupTitle = section.level === 3 && parent && /^Fonts/i.test((parent as Section).title) ? "字型" : "元件";
    const [name, license] = section.title.includes(" — ") ? section.title.split(" — ") : [section.title, ""];
    add(group, { name: plain(name!), license: license?.trim() || detectLicense(section.lines), blocks: blocksOf(section.lines) });
  });
  return GROUPS.map((title) => ({ title, entries: groups.get(title)! })).filter((group) => group.entries.length);
}
