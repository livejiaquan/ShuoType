import { existsSync, readFileSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { test } from 'node:test';
import assert from 'node:assert/strict';
const read = path => readFileSync(new URL(path, import.meta.url), 'utf8');
test('batch C registered commands equal APP_COMMANDS and selection permissions stay main-only', () => {
  const handler = read('../src-tauri/src/lib.rs').split('generate_handler![')[1].split(']')[0].split(',').map(x => x.trim()).filter(Boolean).sort();
  const manifest = [...read('../src-tauri/build.rs').split('const APP_COMMANDS:')[1].split('];')[0].matchAll(/"(\w+)"/g)].map(x => x[1]).sort();
  assert.deepEqual(manifest, handler);
  const main = JSON.parse(read('../src-tauri/capabilities/default.json'));
  const recovery = JSON.parse(read('../src-tauri/capabilities/recovery.json'));
  for (const permission of ['allow-set-rewrite-consent','allow-set-target-language']) {
    assert.ok(main.permissions.includes(permission));
    assert.ok(!recovery.permissions.includes(permission));
  }
});

// 相對模組路徑：涵蓋多行 import、export … from、副作用 import 與動態 import()；
// 略過 import type／export type（型別不會執行）。本體不跨過分號，避免從一個
// 敘述延伸到下一個敘述的 from。
export function relativeImports(source) {
  const specs = [];
  const patterns = [
    /\b(?:import|export)\s+(?!type\b)[^;"'`]*?\bfrom\s*["'](\.[^"']+)["']/g,
    /\bimport\s*["'](\.[^"']+)["']/g,
    /\bimport\(\s*["'](\.[^"']+)["']\s*\)/g,
  ];
  for (const pattern of patterns) for (const m of source.matchAll(pattern)) specs.push(m[1]);
  return specs;
}

test('relative import scan covers multi-line, re-export and dynamic imports', () => {
  const source = [
    'import {',
    '  a,',
    '  b,',
    '} from "./multi";',
    'import type { T } from "./types";',
    'export { c } from "./reexport";',
    'export * from "./star";',
    'export type { U } from "./typeonly";',
    'export const label = "from";',
    'import "./side-effect";',
    'const lazy = () => import("./lazy");',
    'import x from "react";',
  ].join('\n');
  assert.deepEqual(relativeImports(source).sort(), ['./lazy', './multi', './reexport', './side-effect', './star']);
});

test('recovery window components only call commands its capability allows', () => {
  const commands = [...read('../src-tauri/build.rs').split('const APP_COMMANDS:')[1].split('];')[0].matchAll(/"(\w+)"/g)].map(x => x[1]);
  const recovery = JSON.parse(read('../src-tauri/capabilities/recovery.json'));
  // 從 Recovery 頁出發，沿相對 import 走訪。
  const here = path.dirname(fileURLToPath(import.meta.url));
  const resolveModule = base => ['', '.tsx', '.ts', '/index.tsx', '/index.ts'].map(ext => base + ext).find(p => existsSync(p) && statSync(p).isFile());
  const seen = new Set();
  const visit = file => {
    if (!file || seen.has(file)) return;
    seen.add(file);
    for (const spec of relativeImports(readFileSync(file, 'utf8'))) visit(resolveModule(path.resolve(path.dirname(file), spec)));
  };
  visit(resolveModule(path.resolve(here, '../src/pages/Recovery')));
  assert.ok(seen.size >= 2);
  // 指令名稱可能經 command("name") 間接傳入，因此掃所有字串常值並與已註冊指令比對。
  const used = new Set();
  for (const file of seen) for (const m of readFileSync(file, 'utf8').matchAll(/"(\w+)"/g)) if (commands.includes(m[1])) used.add(m[1]);
  assert.ok(used.has('get_stt_services'));
  for (const name of used) assert.ok(recovery.permissions.includes('allow-' + name.replaceAll('_', '-')), `recovery.json 缺 allow-${name}`);
});
