import { createHash } from "node:crypto";
import { copyFileSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join } from "node:path";

const [uiManifestPath, providerDir, themePath, fontPath] = process.argv.slice(2);

const sha256 = (data) => createHash("sha256").update(data).digest("base64");

function patch(path, replacements, append = "") {
	let text = readFileSync(path, "utf8");
	for (const [from, to] of replacements) {
		if (!text.includes(from)) throw new Error(`${path}: ${from} not found`);
		text = text.replaceAll(from, to);
	}
	text += append;
	writeFileSync(path, text);
	return text;
}

patch(join(providerDir, "lib/csp/index.js"), [["    'default-src',\n", "    'default-src',\n    'font-src',\n"]]);
patch(join(providerDir, "router/assets/assets.js"), [
	[`'connect-src': ["'self'"],`, `'connect-src': ["'self'"],\n    'font-src': ["'self'"],`],
]);
patch(join(providerDir, "router/assets/assets-manifest.js"), [
	["[null, 'document', 'style', 'script']", "[null, 'document', 'style', 'script', 'font']"],
]);

const uiDir = dirname(uiManifestPath);
const manifest = JSON.parse(readFileSync(uiManifestPath, "utf8"));
const styles = Object.entries(manifest).filter(([, asset]) => asset.mime === "text/css");
if (styles.length === 0) throw new Error(`${uiManifestPath}: no stylesheet in manifest`);

const theme = readFileSync(themePath, "utf8");
for (const [filename, asset] of styles) {
	if (asset.data) throw new Error(`${filename}: inlined in manifest`);
	const css = patch(
		join(uiDir, filename),
		[
			["--radius:.625rem", "--radius:.25rem"],
			["calc(var(--radius) + 4px)", "var(--radius)"],
			["calc(var(--radius) - 2px)", "var(--radius)"],
			["calc(var(--radius) - 4px)", "var(--radius)"],
			[
				"--primary-foreground:rgb(var(--branding-color-primary-contrast,255 255 255))",
				"--primary-foreground:rgb(255 255 255)",
			],
		],
		theme,
	);
	asset.sha256 = sha256(css);
}

const font = basename(fontPath);
copyFileSync(fontPath, join(uiDir, font));
manifest[font] = { type: "asset", mime: "font/woff2", sha256: sha256(readFileSync(fontPath)) };

writeFileSync(uiManifestPath, JSON.stringify(manifest));
