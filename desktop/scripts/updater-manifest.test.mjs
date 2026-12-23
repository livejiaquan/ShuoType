import test from "node:test";
import assert from "node:assert/strict";
import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { readFileSync } from "node:fs";
import { manifest, missingReleaseSettings, parsePublicKey, parseSignature, verifyUpdate } from "./updater-manifest.mjs";

// 用 Node 自己產生的 Ed25519 金鑰組出 Tauri／minisign 格式，不需要真的發布金鑰。
function keypair(keyId = Buffer.from("0102030405060708", "hex")) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const raw = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  const line = Buffer.concat([Buffer.from("Ed"), keyId, raw]).toString("base64");
  const encoded = Buffer.from(`untrusted comment: minisign public key: TEST\n${line}\n`).toString("base64");
  const signFile = (file, { prehashed = true, id = keyId } = {}) => {
    const message = prehashed ? createHash("blake2b512").update(file).digest() : file;
    const body = Buffer.concat([Buffer.from(prehashed ? "ED" : "Ed"), id, sign(null, message, privateKey)]).toString("base64");
    return Buffer.from(`untrusted comment: signature from tauri secret key\n${body}\ntrusted comment: timestamp:1\tfile:app.tar.gz\nAAAA\n`).toString("base64");
  };
  return { publicKey: encoded, signFile };
}

test("an update signed with the embedded key verifies, in both minisign modes", () => {
  const { publicKey, signFile } = keypair();
  const file = Buffer.from("ShuoType.app.tar.gz contents");
  assert.doesNotThrow(() => verifyUpdate({ file, signature: signFile(file), publicKey }));
  assert.doesNotThrow(() => verifyUpdate({ file, signature: signFile(file, { prehashed: false }), publicKey }));
  assert.equal(parsePublicKey(publicKey).key.length, 32);
  assert.equal(parseSignature(signFile(file)).signature.length, 64);
});

test("a changed file, another key, or a damaged signature stops the release", () => {
  const { publicKey, signFile } = keypair();
  const other = keypair(Buffer.from("ffffffffffffffff", "hex"));
  const file = Buffer.from("genuine");
  assert.throws(() => verifyUpdate({ file: Buffer.from("tampered"), signature: signFile(file), publicKey }), /簽章驗證失敗/);
  assert.throws(() => verifyUpdate({ file, signature: other.signFile(file), publicKey }), /另一把金鑰/);
  // 金鑰代號相同但其實不是同一把：仍然要驗不過。
  const sameId = keypair();
  assert.throws(() => verifyUpdate({ file, signature: sameId.signFile(file), publicKey }), /簽章驗證失敗/);
  assert.throws(() => verifyUpdate({ file, signature: "bm90IGEgc2lnbmF0dXJl", publicKey }), /格式不對/);
  assert.throws(() => parsePublicKey(""), /格式不對/);
});

test("latest.json points only at this repo's release asset for the same version", () => {
  const { signFile } = keypair();
  const signature = signFile(Buffer.from("x"));
  const body = manifest({ repo: "livejiaquan/ShuoType", version: "0.1.1", signature: `${signature}\n`, asset: "ShuoType_0.1.1_aarch64.app.tar.gz", pubDate: "2026-12-23T00:00:00Z" });
  assert.deepEqual(body, {
    version: "0.1.1",
    notes: "https://github.com/livejiaquan/ShuoType/releases/tag/v0.1.1",
    pub_date: "2026-12-23T00:00:00.000Z",
    platforms: { "darwin-aarch64": { signature, url: "https://github.com/livejiaquan/ShuoType/releases/download/v0.1.1/ShuoType_0.1.1_aarch64.app.tar.gz" } },
  });
  assert.equal(manifest({ repo: "a/b", version: "1.0.0-beta.1", signature, asset: "x.app.tar.gz" }).version, "1.0.0-beta.1");
  for (const bad of [{ version: "v0.1.1" }, { version: "0.1" }, { repo: "livejiaquan" }, { asset: "../evil.app.tar.gz" }, { asset: "ShuoType.dmg" }, { signature: "bm9wZQ==" }]) {
    assert.throws(() => manifest({ repo: "livejiaquan/ShuoType", version: "0.1.1", signature, asset: "ShuoType.app.tar.gz", ...bad }));
  }
});

test("the release config must have a real key, signing identity and endpoint before a release can build", () => {
  const ready = { bundle: { macOS: { signingIdentity: "A".repeat(40) } }, plugins: { updater: { pubkey: "abc", endpoints: ["https://example.com/latest.json"] } } };
  assert.deepEqual(missingReleaseSettings(ready), []);
  assert.deepEqual(missingReleaseSettings({}), ["plugins.updater.pubkey", "bundle.macOS.signingIdentity", "plugins.updater.endpoints"]);
  assert.deepEqual(
    missingReleaseSettings({ ...ready, plugins: { updater: { ...ready.plugins.updater, pubkey: "UPDATER_PUBKEY_NOT_SET" } } }),
    ["plugins.updater.pubkey"],
  );
});

test("the committed release config turns on update files and reads updates from this repo's latest release", () => {
  const config = JSON.parse(readFileSync(new URL("../src-tauri/tauri.release.conf.json", import.meta.url), "utf8"));
  assert.equal(config.bundle.createUpdaterArtifacts, true);
  assert.deepEqual(config.plugins.updater.endpoints, ["https://github.com/livejiaquan/ShuoType/releases/latest/download/latest.json"]);
  // 不可以放寬安全設定。
  for (const key of ["dangerousInsecureTransportProtocol", "dangerousAcceptInvalidCerts", "dangerousAcceptInvalidHostnames", "allowDowngrades"]) {
    assert.equal(key in config.plugins.updater, false);
  }
});
