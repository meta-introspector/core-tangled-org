import { createHash } from "node:crypto";
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

// what the web container builds from: all of web/ except what it or its tools write there
const generated = new Set([
	"node_modules",
	".svelte-kit",
	".wrangler",
	".git",
	"build",
	"dist",
	"coverage",
	"storybook-static"
]);

const web = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../web");

const filesUnder = (dir: string): string[] =>
	readdirSync(dir, { withFileTypes: true })
		.filter((entry) => !generated.has(entry.name))
		.flatMap((entry) => {
			const file = path.join(dir, entry.name);
			if (entry.isDirectory()) return filesUnder(file);
			return entry.isFile() ? [file] : [];
		});

const hash = createHash("sha1");
for (const file of filesUnder(web).sort()) {
	hash.update(path.relative(web, file)).update("\0").update(readFileSync(file));
}
console.log(hash.digest("hex").slice(0, 16));
