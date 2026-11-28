import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { themeHooks } from "../src/lib/themeHooks.ts";
import { checkThemeClasses } from "./theme-classes.ts";

const src = path.resolve(import.meta.dirname, "../src");
function* sources(): Generator<[string, string]> {
	for (const entry of readdirSync(src, { recursive: true, withFileTypes: true })) {
		if (!entry.isFile()) continue;
		const file = path.join(entry.parentPath, entry.name);
		yield [path.relative(src, file).split(path.sep).join("/"), readFileSync(file, "utf8")];
	}
}

const errors = checkThemeClasses(themeHooks, sources());
if (errors.length) {
	console.error(errors.join("\n"));
	process.exitCode = 1;
}
