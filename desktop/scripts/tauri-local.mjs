import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { resolve } from "node:path";

// 只讀取現有 identity；不建立憑證、不匯入私鑰、不寫入 trust settings。
export function localSigningEnv({
  args,
  env = process.env,
  platform = process.platform,
  findIdentities = () => spawnSync("security", ["find-identity", "-v", "-p", "codesigning"], {
    encoding: "utf8", timeout: 10_000,
  }),
}) {
  if (platform !== "darwin" || !["build", "bundle"].includes(args[0]) || env.CI ||
      Object.hasOwn(env, "APPLE_SIGNING_IDENTITY") ||
      args.some((arg) => arg === "--config" || arg === "-c" || arg.startsWith("--config="))) {
    return { ...env };
  }
  const result = findIdentities();
  if (result.status !== 0) return { ...env };
  // 「Claro Dev」是改名前用同一支腳本建立的憑證，沿用它就不必重建、也不必重新信任。
  const identities = [...result.stdout.matchAll(/^\s*\d+\)\s+([A-Fa-f0-9]{40})\s+"(?:ShuoType|Claro) Dev"\s*$/gm)];
  // 同名多張憑證不猜選哪一張；明確設 APPLE_SIGNING_IDENTITY 才繼續。
  if (identities.length !== 1) return { ...env };
  return { ...env, APPLE_SIGNING_IDENTITY: identities[0][1] };
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const args = process.argv.slice(2);
  const cli = fileURLToPath(new URL("../node_modules/@tauri-apps/cli/tauri.js", import.meta.url));
  const result = spawnSync(process.execPath, [cli, ...args], {
    env: localSigningEnv({ args }), stdio: "inherit",
  });
  if (result.error) console.error("無法啟動 Tauri CLI。", result.error.message);
  process.exitCode = result.status ?? 1;
}
