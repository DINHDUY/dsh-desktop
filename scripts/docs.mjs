import { readdir, readFile } from "node:fs/promises";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const files = [
  "README.md",
  ...(await readdir(join(root, "docs")).then((files) =>
    files.filter((f) => f.endsWith(".md")).map((f) => `docs/${f}`),
  )),
];
for (const file of files) {
  const content = await readFile(join(root, file), "utf8");
  if (
    !content.endsWith("\n") ||
    content.endsWith("\n\n") ||
    /[ \t]+$/mu.test(content)
  )
    throw new Error(`Whitespace error: ${file}`);
  for (const match of content.matchAll(/\]\(([^)]+)\)/gu)) {
    const target = match[1].split("#")[0];
    if (!target || /^(https?:|app:)/u.test(target)) continue;
    await readFile(resolve(dirname(join(root, file)), target)).catch(() => {
      throw new Error(`Broken file link in ${file}: ${target}`);
    });
  }
}
console.log(
  `Documentation links and whitespace passed (${files.length} files)`,
);
