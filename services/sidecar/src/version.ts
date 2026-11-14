import { createRequire } from "node:module";

const packageVersion = (): string => {
  const require = createRequire(import.meta.url);
  const pkg = require("../package.json") as { version?: string };
  return pkg.version ?? "0.0.0";
};

export const appVersion = process.env.ZEE_VERSION ?? process.env.ZEE_BUILD_VERSION ?? packageVersion();
