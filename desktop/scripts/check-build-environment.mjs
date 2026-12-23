import { validateBuildEnvironment } from "./build-environment.mjs";

const errors = validateBuildEnvironment();
if (errors.length > 0) {
  console.error("ShuoType 建置環境尚未就緒：");
  for (const error of errors) console.error(`- ${error}`);
  process.exitCode = 1;
}
