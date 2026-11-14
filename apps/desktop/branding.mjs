import { copyFile } from "node:fs/promises";

const source = new URL("../../zee.svg", import.meta.url);
await Promise.all([
  copyFile(source, new URL("../web/public/zee.svg", import.meta.url)),
  copyFile(source, new URL("src-tauri/icons/source.svg", import.meta.url)),
]);
