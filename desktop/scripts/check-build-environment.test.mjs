import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import test from "node:test";
import { validateBuildEnvironment } from "./build-environment.mjs";

test("rejects source builds outside macOS before checking tool availability", () => {
  let commandChecks = 0;
  const errors = validateBuildEnvironment({
    platform: "linux",
    hasCommand: () => {
      commandChecks += 1;
      return false;
    },
  });

  assert.deepEqual(errors, ["ShuoType 目前只能在 macOS 上建置；偵測到 linux。"]);
  assert.equal(commandChecks, 0);
});

test("rejects an unsupported Node release before checking build tools", () => {
  let commandChecks = 0;
  const errors = validateBuildEnvironment({
    platform: "darwin",
    nodeVersion: "20.18.1",
    hasCommand: () => {
      commandChecks += 1;
      return true;
    },
  });

  assert.deepEqual(errors, [
    "Node.js 20.18.1 不支援；請安裝 Node.js 20.19+ 或 22.12+（https://nodejs.org/）。",
  ]);
  assert.equal(commandChecks, 0);
});

test("lists every missing macOS build tool with an actionable install hint", () => {
  const available = new Set(["swiftc"]);
  const errors = validateBuildEnvironment({
    platform: "darwin",
    nodeVersion: "22.12.0",
    hasCommand: (command) => available.has(command),
  });

  assert.deepEqual(errors, [
    "找不到 rustc；請先安裝 Rust stable（https://rustup.rs/），或執行 rustup default stable。",
    "找不到 cargo；請先安裝 Rust stable（https://rustup.rs/），或執行 rustup default stable。",
    "找不到 cmake；請執行 brew install cmake。",
  ]);
});

test("accepts a macOS host with the required build tools", () => {
  const errors = validateBuildEnvironment({
    platform: "darwin",
    hasCommand: () => true,
  });

  assert.deepEqual(errors, []);
});

test("CLI exits according to validation for the current host", () => {
  const expectedErrors = validateBuildEnvironment();
  const result = spawnSync(process.execPath, ["scripts/check-build-environment.mjs"], {
    cwd: new URL("..", import.meta.url),
    encoding: "utf8",
    timeout: 15_000,
  });

  assert.equal(result.status, expectedErrors.length === 0 ? 0 : 1);
  for (const error of expectedErrors) assert.match(result.stderr, new RegExp(error.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
});
