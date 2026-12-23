import { mkdir, readFile, writeFile } from "node:fs/promises";

const dist = new URL("../dist/", import.meta.url);
const output = new URL("../../output/shuotype-ui-review/", import.meta.url);
let html = await readFile(new URL("qa.html", dist), "utf8");

const scriptTag = html.match(/<script type="module" crossorigin src="\.\/assets\/([^"]+)"><\/script>/);
const styleTag = html.match(/<link rel="stylesheet" crossorigin href="\.\/assets\/([^"]+)">/);
if (!scriptTag || !styleTag) throw new Error("找不到預覽頁面的前端資源");

const script = await readFile(new URL(`assets/${scriptTag[1]}`, dist), "utf8");
let css = await readFile(new URL(`assets/${styleTag[1]}`, dist), "utf8");
const fontPaths = [...new Set([...css.matchAll(/url\((?:\/|\.\/)assets\/([^)]+)\)/g)].map((match) => match[1]))];
for (const fontPath of fontPaths) {
  const font = await readFile(new URL(`assets/${fontPath}`, dist));
  const mime = fontPath.endsWith(".woff2") ? "font/woff2" : "font/woff";
  css = css.replaceAll(`url(/assets/${fontPath})`, `url(data:${mime};base64,${font.toString("base64")})`);
  css = css.replaceAll(`url(./assets/${fontPath})`, `url(data:${mime};base64,${font.toString("base64")})`);
}

html = html
  .replace('get("scenario") || "new-8gb"', 'get("scenario") || "design-review"')
  .replace(scriptTag[0], () => `<script type="module">${script.replaceAll("</script", "<\\/script")}</script>`)
  .replace(styleTag[0], () => `<style>${css}</style>`)
  .replace("<title>ShuoType User Journey QA</title>", "<title>ShuoType UI 設計預覽</title>");

const remainingAsset = html.match(/\b(?:src|href)="\.\/assets\/[^" ]+|url\((?:\/|\.\/)assets\/[^)]+/);
if (remainingAsset) {
  throw new Error(`輸出的 HTML 仍依賴外部前端資源：${html.slice(Math.max(0, remainingAsset.index - 80), remainingAsset.index + 120)}`);
}

await mkdir(output, { recursive: true });
const outputFile = new URL("ShuoType-UI-preview.html", output);
await writeFile(outputFile, html);
console.log(`Exported ${outputFile.pathname}`);
