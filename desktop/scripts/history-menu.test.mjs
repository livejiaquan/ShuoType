import test from 'node:test';
import assert from 'node:assert/strict';
import { readFile, mkdtemp, writeFile, rm } from 'node:fs/promises';
import { writeFileSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

test('p08 menu counts today like the activity calendar and lists recent texts, marking undelivered ones', { skip: process.platform !== 'darwin' }, async () => {
  const source = await readFile(new URL('../../prototype/mic_indicator.swift', import.meta.url), 'utf8');
  const start = source.indexOf('    private func readHistory()');
  const end = source.indexOf('    private func rebuildRecentMenu', start);
  const entryStart = source.indexOf('private struct RecentEntry');
  const entryEnd = source.indexOf('class MenuBarController', entryStart);
  const truncatedStart = source.indexOf('    private func truncated(');
  const truncatedEnd = source.indexOf('    @objc private func copyRecent', truncatedStart);
  assert.ok(start >= 0 && end > start);
  assert.ok(entryStart >= 0 && entryEnd > entryStart);
  assert.ok(truncatedStart >= 0 && truncatedEnd > truncatedStart);
  const dir = await mkdtemp(join(tmpdir(), 'shuotype-history-menu-'));
  try {
    const harness = `import Foundation
let HISTORY_PATH = CommandLine.arguments[1]
${source.slice(entryStart, entryEnd).replace('private struct', 'struct')}
class Fixture {
${source.slice(start, end).replace('private func', 'func')}
${source.slice(truncatedStart, truncatedEnd).replace('private func', 'func')}
}
let f = Fixture()
// 只讀不寫：給 JS 產生的大檔用，印出 readHistory 的結果。
if CommandLine.arguments.count > 2 && CommandLine.arguments[2] == "read" {
    let h = f.readHistory()
    let out: [String: Any] = ["todayCount": h.todayCount, "todayChars": h.todayChars,
        "recent": h.recent.map { ["text": $0.text, "delivered": $0.delivered] }]
    print(String(data: try JSONSerialization.data(withJSONObject: out), encoding: .utf8)!)
    exit(0)
}
let formatter = DateFormatter()
formatter.locale = Locale(identifier: "en_US_POSIX")
formatter.dateFormat = "yyyy-MM-dd'T'HH:mm:ssxxx"
let noon = Calendar.current.date(bySettingHour: 12, minute: 0, second: 0, of: Date())!
let ts = formatter.string(from: noon)
let yesterday = formatter.string(from: Calendar.current.date(byAdding: .day, value: -1, to: noon)!)
let pasted = "{\\"ts\\":\\"\\(ts)\\",\\"status\\":\\"pasted\\",\\"text\\":\\"字\\"}"
let successes: [String] = Array(repeating: pasted, count: 201)
let successContent: String = successes.joined(separator: "\\n")
try successContent.write(toFile: HISTORY_PATH, atomically: true, encoding: .utf8)
let count = f.readHistory().todayCount
let chars = f.readHistory().todayChars
var failures: [String] = [
    "{\\"ts\\":\\"\\(yesterday)\\",\\"status\\":\\"pasted\\",\\"text\\":\\"昨天\\"}",
    "{\\"ts\\":\\"\\(ts)\\",\\"status\\":\\"pasted\\",\\"text\\":\\" \\\\u3000 \\"}",
    pasted, "{\\"ts\\":\\"\\(ts)\\",\\"status\\":\\"recovered\\",\\"text\\":\\"重試取回\\"}", "{\\"ts\\":\\"\\(ts)\\",\\"status\\":\\"translate_failed\\",\\"text\\":\\"保留的原文\\"}",
    "{\\"ts\\":\\"\\(ts)\\",\\"status\\":\\"paste_failed\\",\\"text\\":\\"a b\\"}",
    "{\\"ts\\":\\"\\(ts)\\",\\"status\\":\\"focus_changed\\",\\"text\\":\\"換了\\"}"]
for _ in 0..<200 { failures.append("{\\"status\\":\\"error\\"}") }
let failureContent: String = failures.joined(separator: "\\n")
try failureContent.write(toFile: HISTORY_PATH, atomically: true, encoding: .utf8)
let mixed = f.readHistory()
let result: [String: Any] = ["count": count, "chars": chars, "mixedCount": mixed.todayCount, "mixedChars": mixed.todayChars,
    "recent": mixed.recent.map { ["text": $0.text, "delivered": $0.delivered] },
    "short": f.truncated("三十字內", limit: 30), "long": f.truncated(String(repeating: "字", count: 31), limit: 30)]
let data = try JSONSerialization.data(withJSONObject: result)
print(String(data: data, encoding: .utf8)!)
`;
    const script = join(dir, 'fixture.swift');
    await writeFile(script, harness);
    const binary = join(dir, 'fixture');
    execFileSync('swiftc', [script, '-o', binary], { env: { ...process.env, CLANG_MODULE_CACHE_PATH: process.env.CLANG_MODULE_CACHE_PATH || join(dir, 'cache') }, stdio: 'pipe' });
    const result = JSON.parse(execFileSync(binary, [join(dir, 'history.jsonl')], { encoding: 'utf8' }));
    assert.deepEqual(result, {
      // 同主視窗活動日曆（history.rs summarize_usage）：pasted、paste_failed、focus_changed 都算，
      // 只有空白的不算，字數只算非空白字元，昨天的不算。
      count: 201, chars: 201, mixedCount: 3, mixedChars: 5,
      recent: [
        { text: '換了', delivered: false },
        { text: 'a b', delivered: false },
        { text: '保留的原文', delivered: false },
        { text: '重試取回', delivered: true },
        { text: '字', delivered: true },
      ],
      short: '三十字內', long: `${'字'.repeat(30)}…`,
    });

    // 大於一段（64KB）的檔案：readHistory 從檔尾一段一段往回讀，跨段的行要接回去、讀到昨天就停。
    // 對照組是逐行把整個檔案算一次（同 history.rs summarize_usage 的規則）。
    const readBig = (content) => {
      const path = join(dir, 'big.jsonl');
      writeFileSync(path, content);
      return JSON.parse(execFileSync(binary, [path, 'read'], { encoding: 'utf8' }));
    };
    const big = bigHistory();
    for (const shift of big.shifts) {
      const content = big.build(shift);
      assert.deepEqual(readBig(content), lineByLine(content), `boundary shift ${shift}`);
    }
    // 檔尾有換行也一樣。
    const withNewline = `${big.build(0)}\n`;
    assert.deepEqual(readBig(withNewline), lineByLine(withNewline));
    // 讀到昨天的紀錄就不再往前讀：昨天之前若混進一筆今天的（實際上 Rust 依時間順序寫，不會發生），
    // 不會被算進去。昨天的紀錄超過一段，這筆落在更前面的段落。
    const stray = JSON.stringify({ ts: localTs(atNoon(0)), status: 'pasted', text: '不該讀到' });
    assert.deepEqual(readBig(`${stray}\n${big.build(0)}`), lineByLine(big.build(0)));
  } finally { await rm(dir, { recursive: true, force: true }); }
});

const CHUNK = 64 * 1024;
const pad2 = (n) => String(n).padStart(2, '0');
function atNoon(daysAgo) {
  const d = new Date();
  d.setHours(12, 0, 0, 0);
  d.setDate(d.getDate() - daysAgo);
  return d;
}
// 本機時區、和 Rust append_entry 同格式（%Y-%m-%dT%H:%M:%S%:z）。
function localTs(d) {
  const offset = -d.getTimezoneOffset();
  const abs = Math.abs(offset);
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())}T${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`
    + `${offset >= 0 ? '+' : '-'}${pad2(Math.floor(abs / 60))}:${pad2(abs % 60)}`;
}

// 逐行對照：pasted、paste_failed、focus_changed 且日期是今天才算，只有空白的不算，字數只算非空白字元；
// 最近 5 筆是有文字的最後 5 行，新的在前。測試資料的空白只用半形空白與全形空白，JS 與 Swift 的判斷一致。
function lineByLine(content) {
  const start = new Date();
  start.setHours(0, 0, 0, 0);
  const end = new Date(start);
  end.setDate(end.getDate() + 1);
  let todayCount = 0;
  let todayChars = 0;
  const withText = [];
  for (const line of content.split('\n')) {
    let entry;
    try { entry = JSON.parse(line); } catch { continue; }
    if (!entry || typeof entry !== 'object' || Array.isArray(entry)) continue;
    const text = typeof entry.text === 'string' ? entry.text : '';
    if (text) withText.push({ text, delivered: entry.status === 'pasted' || entry.status === 'recovered' });
    const date = typeof entry.ts === 'string' ? new Date(entry.ts) : null;
    if (!date || !(date >= start && date < end)) continue;
    if (!['pasted', 'paste_failed', 'focus_changed'].includes(entry.status)) continue;
    const chars = [...text].filter((c) => !/\s/u.test(c)).length;
    if (chars > 0) {
      todayCount += 1;
      todayChars += chars;
    }
  }
  return { todayCount, todayChars, recent: withText.slice(-5).reverse() };
}

// 前面是超過一段的昨天紀錄，後面是跨好幾段的今天紀錄，中間一行超過 64KB，檔尾不換行。
// build(shift) 只改最後一行的長度，讓每個分段邊界一起往後移；shifts 讓第一個邊界剛好落在
// 換行上、換行之後、行首後一兩個位元組，以及 UTF-8 中文字中間。
function bigHistory() {
  const yesterday = localTs(atNoon(1));
  const today = localTs(atNoon(0));
  const lines = [];
  for (let i = 0; i < 1500; i += 1) {
    lines.push(JSON.stringify({ ts: yesterday, status: 'pasted', text: `昨天的第${i}筆聽寫內容` }));
  }
  const statuses = ['pasted', 'paste_failed', 'focus_changed', 'translate_failed', 'recovered'];
  for (let i = 0; i < 2400; i += 1) {
    if (i === 300) {
      lines.push(JSON.stringify({ ts: today, status: 'pasted', text: `很長的一段${'長'.repeat(25000)}` }));
    }
    if (i % 97 === 0) lines.push(JSON.stringify({ status: 'error' }));
    if (i % 89 === 0) lines.push(JSON.stringify({ ts: today, status: 'pasted', text: ' 　 ' }));
    lines.push(JSON.stringify({ ts: today, status: statuses[i % statuses.length], text: `今天第${i}筆 中英 mixed 文字` }));
  }
  lines.push(JSON.stringify({ ts: today, status: 'focus_changed', text: '倒數第三' }));
  lines.push(JSON.stringify({ status: 'error' }));
  lines.push(JSON.stringify({ ts: today, status: 'pasted', text: '  ' }));
  const head = lines.join('\n');
  const build = (shift) => `${head}\n${JSON.stringify({ ts: today, status: 'pasted', text: `最後一筆${'x'.repeat(8 + shift)}` })}`;
  // 找第一個分段邊界附近的換行，算出要把最後一行加長多少，邊界才會剛好落在換行之後。
  const base = Buffer.from(build(0));
  const newline = base.indexOf(0x0a, base.length - CHUNK - 1);
  const aligned = newline + 1 - (base.length - CHUNK);
  // 換行之後第一個 UTF-8 後續位元組（中文字的第二個位元組）。
  let continuation = newline + 1;
  while ((base[continuation] & 0xc0) !== 0x80) continuation += 1;
  assert.ok(newline > 0 && aligned >= 0 && aligned < 200);
  assert.ok(base.length > 6 * CHUNK);
  const midChar = aligned + continuation - newline - 1;
  return { build, shifts: [aligned - 1, aligned, aligned + 1, aligned + 2, midChar].filter((s) => s >= -8) };
}
