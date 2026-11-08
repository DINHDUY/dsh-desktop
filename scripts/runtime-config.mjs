import { writeFile, appendFile, readFile } from "node:fs/promises";
import { join } from "node:path";
import { validateDelivery } from "./runtime-delivery.mjs";
const runtime = JSON.parse(
  process.env.DSH_RUNTIME_JSON ||
    (process.env.DSH_RUNTIME_MANIFEST_FILE
      ? await readFile(process.env.DSH_RUNTIME_MANIFEST_FILE, "utf8")
      : "null"),
);
validateDelivery(runtime, process.platform);
const file = process.env.GITHUB_ENV
  ? join(process.env.RUNNER_TEMP, "dsh-runtime.json")
  : "resources/runtime.json";
await writeFile(file, JSON.stringify(runtime));
if (process.env.GITHUB_ENV)
  await appendFile(
    process.env.GITHUB_ENV,
    `DSH_RUNTIME_MANIFEST_FILE=${file}\n`,
  );
console.log("Verified runtime delivery configuration written");
