import { createHash } from "node:crypto";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

const replacements = [
	["--radius:.625rem", "--radius:.25rem"],
	[
		"--primary-foreground:rgb(var(--branding-color-primary-contrast,255 255 255))",
		"--primary-foreground:rgb(255 255 255)",
	],
];

const manifestPath = process.argv[2];
const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
const styles = Object.entries(manifest).filter(([, asset]) => asset.mime === "text/css");
if (styles.length === 0) throw new Error(`${manifestPath}: no stylesheet in manifest`);

for (const [filename, asset] of styles) {
	if (asset.data) throw new Error(`${filename}: inlined in manifest`);
	const path = join(dirname(manifestPath), filename);
	let css = readFileSync(path, "utf8");
	for (const [from, to] of replacements) {
		if (!css.includes(from)) throw new Error(`${filename}: ${from} not found`);
		css = css.replaceAll(from, to);
	}
	writeFileSync(path, css);
	asset.sha256 = createHash("sha256").update(css).digest("base64");
}

writeFileSync(manifestPath, JSON.stringify(manifest));
