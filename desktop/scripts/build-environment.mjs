import { spawnSync } from "node:child_process";

const REQUIRED_TOOLS = [
  {
    command: "rustc",
    missing: "找不到 rustc；請先安裝 Rust stable（https://rustup.rs/），或執行 rustup default stable。",
  },
  {
    command: "cargo",
    missing: "找不到 cargo；請先安裝 Rust stable（https://rustup.rs/），或執行 rustup default stable。",
  },
  {
    command: "swiftc",
    missing: "找不到 swiftc；請先安裝 Xcode Command Line Tools（xcode-select --install）。",
  },
  {
    command: "cmake",
    missing: "找不到 cmake；請執行 brew install cmake。",
  },
];

function commandExists(command) {
  return spawnSync(command, ["--version"], {
    stdio: "ignore",
    timeout: 10_000,
  }).status === 0;
}

function supportsBuild(nodeVersion) {
  const [major, minor] = nodeVersion.split(".").map(Number);
  return major === 20 ? minor >= 19 : major > 22 || (major === 22 && minor >= 12);
}

export function validateBuildEnvironment({
  platform = process.platform,
  nodeVersion = process.versions.node,
  hasCommand = commandExists,
} = {}) {
  if (platform !== "darwin") {
    return [`ShuoType 目前只能在 macOS 上建置；偵測到 ${platform}。`];
  }

  if (!supportsBuild(nodeVersion)) {
    return [
      `Node.js ${nodeVersion} 不支援；請安裝 Node.js 20.19+ 或 22.12+（https://nodejs.org/）。`,
    ];
  }

  return REQUIRED_TOOLS.filter(({ command }) => !hasCommand(command)).map(
    ({ missing }) => missing,
  );
}
