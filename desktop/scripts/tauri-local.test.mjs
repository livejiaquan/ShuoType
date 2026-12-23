import test from "node:test";
import assert from "node:assert/strict";
import { localSigningEnv } from "./tauri-local.mjs";

const hash = "A".repeat(40);
const identity = `  1) ${hash} "ShuoType Dev"\n     1 valid identities found\n`;
const found = () => ({ status: 0, stdout: identity });

test("local bundle selects the unique existing ShuoType Dev identity", () => {
  for (const command of ["build", "bundle"]) {
    assert.equal(localSigningEnv({ args: [command], env: {}, platform: "darwin", findIdentities: found }).APPLE_SIGNING_IDENTITY, hash);
  }
});

test("an identity created before the rename is still picked up", () => {
  const legacy = () => ({ status: 0, stdout: `  1) ${hash} "Claro Dev"\n     1 valid identities found\n` });
  assert.equal(localSigningEnv({ args: ["build"], env: {}, platform: "darwin", findIdentities: legacy }).APPLE_SIGNING_IDENTITY, hash);
});

test("release, explicit signing/configuration and dev never trigger identity lookup", () => {
  const findIdentities = () => { throw new Error("unexpected keychain lookup"); };
  for (const [args, env, platform] of [
    [["build"], { CI: "true" }, "darwin"],
    [["build"], { APPLE_SIGNING_IDENTITY: "Developer ID Application" }, "darwin"],
    [["build"], { APPLE_SIGNING_IDENTITY: "-" }, "darwin"],
    [["build", "--config", "custom.json"], {}, "darwin"],
    [["build", "--config={}"], {}, "darwin"],
    [["dev"], {}, "darwin"],
    [["build"], {}, "linux"],
  ]) {
    assert.deepEqual(localSigningEnv({ args, env, platform, findIdentities }), env);
  }
});

test("missing, ambiguous and failed identities retain Tauri defaults", () => {
  for (const result of [
    { status: 0, stdout: "0 valid identities found" },
    { status: 1, stdout: identity },
    { status: 0, stdout: identity + identity },
  ]) {
    assert.deepEqual(localSigningEnv({ args: ["build"], env: {}, platform: "darwin", findIdentities: () => result }), {});
  }
});
