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
patch(join(providerDir, "router/assets/assets.js"), [["'img-src': ['https:'],", "'img-src': ['https:', 'data:'],"]]);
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
		],
		theme,
	);
	asset.sha256 = sha256(css);
}

const scripts = [
	[/flag:`[\u{1F1E6}-\u{1F1FF}]{2}`/gu, "flag:``"],
	[
		/(side:\w+=`bottom`,sideOffset:\w+=)4(,align:\w+=)`center`(,alignOffset:\w+=0,alignItemWithTrigger:\w+=)!0/g,
		"$18$2`start`$3!1",
	],
];
const hits = scripts.map(() => 0);
for (const [filename, asset] of Object.entries(manifest)) {
	if (asset.type !== "chunk") continue;
	const path = join(uiDir, filename);
	let js = readFileSync(path, "utf8");
	scripts.forEach(([pattern, replacement], i) => {
		js = js.replace(pattern, (...match) => {
			hits[i]++;
			return replacement.replace(/\$(\d)/g, (_, n) => match[n]);
		});
	});
	writeFileSync(path, js);
	asset.sha256 = sha256(js);
}
scripts.forEach(([pattern], i) => {
	if (hits[i] === 0) throw new Error(`${uiDir}: ${pattern} not found`);
});

const font = basename(fontPath);
copyFileSync(fontPath, join(uiDir, font));
manifest[font] = { type: "asset", mime: "font/woff2", sha256: sha256(readFileSync(fontPath)) };

writeFileSync(uiManifestPath, JSON.stringify(manifest));
