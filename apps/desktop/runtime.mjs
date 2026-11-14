import { createHash } from "node:crypto";
import { createReadStream } from "node:fs";
import { copyFile, stat } from "node:fs/promises";

const digest = async (file) => {
  const hash = createHash("sha256");
  for await (const chunk of createReadStream(file)) hash.update(chunk);
  return hash.digest("hex");
};

export async function copyIfChanged(source, destination) {
  const existing = await stat(destination).catch((error) => {
    if (error.code === "ENOENT") return null;
    throw error;
  });
  if (existing && existing.size === (await stat(source)).size && await digest(source) === await digest(destination)) return false;
  await copyFile(source, destination);
  return true;
}
