// Writes the pictures that a CI log holds as text (`PNG name data`) to files.
//   gh api repos/OWNER/REPO/actions/jobs/ID/logs | node show.mjs FOLDER
import { mkdirSync, writeFileSync } from "node:fs";
import { createInterface } from "node:readline";

const folder = process.argv[2] ?? "pictures";
mkdirSync(folder, { recursive: true });
for await (const line of createInterface({ input: process.stdin })) {
  const [, name, data] = /PNG ([\w-]+) ([A-Za-z0-9+/=]+)$/.exec(line) ?? [];
  if (!name) continue;
  writeFileSync(`${folder}/${name}.png`, data, "base64");
  console.log(`${folder}/${name}.png`);
}
