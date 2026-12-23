// 發布流程用：確認更新檔的簽章對得上 App 內建的更新公鑰，再產生 App 內更新讀取的 latest.json。
// 簽章格式是 Tauri 使用的 minisign（Ed25519，內容先做 BLAKE2b-512 雜湊）。只用 Node 內建模組。
import { createHash, createPublicKey, verify } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { resolve } from "node:path";

export const PLATFORM = "darwin-aarch64";
export const NOT_SET = "_NOT_SET";

// Tauri 把 minisign 的公鑰檔與簽章檔整個再包一層 base64；真正的資料在不是註解的第一行。
function payload(encoded, what) {
  const text = Buffer.from(String(encoded).trim(), "base64").toString("utf8");
  const line = text.split(/\r?\n/).find((entry) => entry.trim() && !/^(un)?trusted comment:/.test(entry));
  if (!line) throw new Error(`${what}格式不對`);
  return Buffer.from(line.trim(), "base64");
}

/** 設定檔 `plugins.updater.pubkey` → 金鑰代號與 32 位元組公鑰。 */
export function parsePublicKey(encoded) {
  const raw = payload(encoded, "更新公鑰");
  if (raw.length !== 42 || raw.subarray(0, 2).toString("latin1") !== "Ed") throw new Error("更新公鑰格式不對");
  return { keyId: raw.subarray(2, 10), key: raw.subarray(10) };
}

/** `.sig` 檔內容 → 金鑰代號、64 位元組簽章，以及內容是否先雜湊過。 */
export function parseSignature(encoded) {
  const raw = payload(encoded, "更新簽章");
  const algorithm = raw.subarray(0, 2).toString("latin1");
  if (raw.length !== 74 || !["ED", "Ed"].includes(algorithm)) throw new Error("更新簽章格式不對");
  return { prehashed: algorithm === "ED", keyId: raw.subarray(2, 10), signature: raw.subarray(10) };
}

/** 更新檔、它的簽章、App 內建的公鑰三者要對得上；對不上就丟錯，發布流程在上傳前停下。 */
export function verifyUpdate({ file, signature, publicKey }) {
  const pub = parsePublicKey(publicKey);
  const sig = parseSignature(signature);
  if (!pub.keyId.equals(sig.keyId)) throw new Error("更新檔是用另一把金鑰簽的，和 App 內建的更新公鑰不符");
  const message = sig.prehashed ? createHash("blake2b512").update(file).digest() : file;
  const key = createPublicKey({
    key: Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), pub.key]),
    format: "der",
    type: "spki",
  });
  if (!verify(null, message, key, sig.signature)) throw new Error("更新檔的簽章驗證失敗");
}

/** 發布設定還留著佔位字串（金鑰還沒產生）時回傳缺的項目。 */
export function missingReleaseSettings(config) {
  const missing = [];
  const pubkey = config?.plugins?.updater?.pubkey;
  const identity = config?.bundle?.macOS?.signingIdentity;
  if (!pubkey || String(pubkey).includes(NOT_SET)) missing.push("plugins.updater.pubkey");
  if (!identity || String(identity).includes(NOT_SET)) missing.push("bundle.macOS.signingIdentity");
  if (!config?.plugins?.updater?.endpoints?.length) missing.push("plugins.updater.endpoints");
  return missing;
}

/** latest.json 的內容。下載網址只接受這個 repo 同一版 Release 的附檔。 */
export function manifest({ repo, version, signature, asset, notes, pubDate = new Date() }) {
  if (!/^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/.test(version)) throw new Error(`版本號不對：${version}`);
  if (!/^[A-Za-z0-9._-]+\/[A-Za-z0-9._-]+$/.test(repo)) throw new Error(`repo 不對：${repo}`);
  if (!/^[A-Za-z0-9._-]+\.app\.tar\.gz$/.test(asset)) throw new Error(`更新檔名不對：${asset}`);
  parseSignature(signature);
  return {
    version,
    notes: notes ?? `https://github.com/${repo}/releases/tag/v${version}`,
    pub_date: new Date(pubDate).toISOString(),
    platforms: {
      [PLATFORM]: {
        signature: String(signature).trim(),
        url: `https://github.com/${repo}/releases/download/v${version}/${asset}`,
      },
    },
  };
}

function args(argv) {
  const options = {};
  for (let index = 0; index < argv.length; index += 2) {
    const name = argv[index];
    if (!name?.startsWith("--") || argv[index + 1] === undefined) throw new Error(`參數不對：${name}`);
    options[name.slice(2)] = argv[index + 1];
  }
  return options;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    const options = args(process.argv.slice(2));
    const config = JSON.parse(readFileSync(options.config, "utf8"));
    const missing = missingReleaseSettings(config);
    if (missing.length) throw new Error(`發布設定還沒填：${missing.join("、")}。見 docs/RELEASE.md「第一次設定」。`);
    if (options.check === "config") {
      console.log("發布設定完整。");
    } else {
      const signature = readFileSync(options.signature, "utf8");
      verifyUpdate({ file: readFileSync(options.archive), signature, publicKey: config.plugins.updater.pubkey });
      const body = manifest({ repo: options.repo, version: options.version, signature, asset: options.asset });
      writeFileSync(options.out, `${JSON.stringify(body, null, 2)}\n`);
      console.log(`更新檔簽章驗證通過，已寫出 ${options.out}`);
    }
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
