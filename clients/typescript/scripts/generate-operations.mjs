// Regenerates src/operations.ts from the repository OpenAPI document.
//
//   node scripts/generate-operations.mjs
//
// The script is a development convenience only: it is not shipped in the
// published tarball (package.json "files" is dist + README only) and has no
// runtime dependencies.
import { readFile, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const specPath = resolve(here, "../../../openapi.json");
const outPath = resolve(here, "../src/operations.ts");

const spec = JSON.parse(await readFile(specPath, "utf8"));

const operations = [];
const kinds = new Map();
for (const [path, item] of Object.entries(spec.paths ?? {})) {
  if (!path.startsWith("/ops/")) continue;
  const post = item?.post;
  if (!post) continue;
  const name = post["x-kolo-operation"] ?? path.slice("/ops/".length);
  if (path !== `/ops/${name}`) {
    throw new Error(`operation name ${name} does not match path ${path}`);
  }
  operations.push(name);
  kinds.set(name, post["x-kolo-kind"] ?? "read");
}

operations.sort();
if (operations.length !== 28) {
  throw new Error(`expected 28 /ops/* operations, found ${operations.length}`);
}

const lines = operations.map((name) => `  ${JSON.stringify(name)},`).join("\n");
const kindLines = operations
  .map((name) => `  ${JSON.stringify(name)}: ${JSON.stringify(kinds.get(name))},`)
  .join("\n");

const source = `// AUTO-GENERATED from openapi.json by scripts/generate-operations.mjs.
// Do not edit by hand; run \`npm run generate\` from clients/typescript.
// openapi: ${spec.openapi} | info.version: ${spec.info?.version ?? "unknown"}

/** Every operation registered under POST /ops/{operation}. 28 members. */
export const KOLO_OPERATIONS = [
${lines}
] as const;

/** Name of a Kolo ledger operation accepted by {@link KoloClient.call}. */
export type KoloOperation = (typeof KOLO_OPERATIONS)[number];

/** Whether an operation mutates the ledger ("write") or only reads it ("read"). */
export type KoloOperationKind = "read" | "write";

/** Operation kind as published by the OpenAPI \`x-kolo-kind\` extension. */
export const KOLO_OPERATION_KINDS = {
${kindLines}
} as const satisfies Record<KoloOperation, KoloOperationKind>;
`;

await writeFile(outPath, source, "utf8");
console.log(`wrote ${outPath} (${operations.length} operations)`);
