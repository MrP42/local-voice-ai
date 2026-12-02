// Gegen den bereits laufenden Vite-Dev-Server; keine Installation, kein eigener Server.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const hash = createHash("sha1")
  .update(root.toLowerCase())
  .digest()
  .readUInt32BE(0);
const port = Number(process.env.LV_DEV_PORT) || 21000 + (hash % 4000) * 2;
try {
  const response = await fetch(`http://localhost:${port}/`, {
    signal: AbortSignal.timeout(5000),
  });
  if (!response.ok) throw new Error("server");
} catch {
  console.error(
    `Vite-Dev-Server auf Port ${port} nicht erreichbar. LV_DEV_PORT passend zum laufenden Server setzen.`,
  );
  process.exit(1);
}
const result = spawnSync(
  process.execPath,
  [
    resolve(root, "node_modules/@playwright/test/cli.js"),
    "test",
    "tests/meeting-y5.spec.ts",
    "--project=chromium",
    "--grep",
    "Vorschau Y5",
    "--workers=1",
    "--reporter=line",
  ],
  {
    cwd: root,
    stdio: "inherit",
    env: {
      ...process.env,
      CI: "",
      LV_DEV_PORT: String(port),
      LV_Y5_PREVIEW: "1",
      LV_SHOT_DIR: resolve(root, "docs/vorschau/aufnahmen-ruhig"),
    },
  },
);
process.exit(result.status ?? 1);
