import { createHash } from "node:crypto";
import { copyFileSync, existsSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { basename, dirname, join } from "node:path";

const [appDir, iconDir, themePath, fontPath] = process.argv.slice(2);

function packageDir(from, name) {
	for (const dir of createRequire(join(from, "/")).resolve.paths(name)) {
		const candidate = join(dir, name);
		if (existsSync(candidate)) return realpathSync(candidate);
	}
	throw new Error(`${name} not resolvable from ${from}`);
}

const pdsDir = packageDir(appDir, "@atproto/pds");
const providerDir = join(packageDir(pdsDir, "@atproto/oauth-provider"), "dist");
const uiManifestPath = createRequire(join(providerDir, "router/assets/assets.js")).resolve(
	"@atproto/oauth-provider-ui/bundle-manifest.json",
);

const sha256 = (data) => createHash("sha256").update(data).digest("base64");

function patch(path, replacements, { all = false, append = "" } = {}) {
	let text = readFileSync(path, "utf8");
	for (const [from, to] of replacements) {
		const count = text.split(from).length - 1;
		if (all ? count === 0 : count !== 1) throw new Error(`${path}: expected ${all ? "some" : "one"} ${from}, found ${count}`);
		text = text.replaceAll(from, () => to);
	}
	text += append;
	writeFileSync(path, text);
	return text;
}

const uiDir = dirname(uiManifestPath);
const manifest = JSON.parse(readFileSync(uiManifestPath, "utf8"));
const icon = (name) => readFileSync(join(iconDir, name + ".svg"), "utf8").trim();

// The OAuth bundle ships declarative icon nodes. Keep their component props and
// selectors while changing the artwork and viewBox to the pack's filled SVGs.
const providerIcons = {
	"arrow-left": "arrow-left",
	"at-sign": "at",
	atom: "orbit-dot",
	"badge-check": "seal-check",
	"book-open": "book",
	check: "check",
	"chevron-down": "chevron-down",
	"chevron-right": "chevron-right",
	"chevron-up": "chevron-up",
	"circle-alert": "diamond-alert",
	"circle-check": "status-success",
	"circle-question-mark": "question",
	copy: "copy",
	"ellipsis-vertical": "ellipsis-vertical",
	eye: "eye",
	"eye-off": "eye-off",
	globe: "globe",
	hand: "shield-slash",
	hash: "hash",
	house: "home",
	"id-card": "identity",
	info: "info",
	"loader-circle": "spinner",
	lock: "lock",
	"log-out": "sign-out",
	mail: "envelope",
	"message-circle-more": "speech",
	"monitor-smartphone": "monitor-phone",
	moon: "moon",
	"octagon-x": "status-failed",
	"panel-left": "sidebar",
	search: "magnifying-glass",
	send: "send",
	"shield-alert": "shield-alert",
	"shield-check": "shield",
	sun: "sun",
	trash: "trash",
	"triangle-alert": "triangle-alert",
	user: "person",
	users: "people",
	x: "cross",
};
const iconDefinition = /\{name:\x60([a-z\d-]+)\x60,size:24,node:\[\[[\s\S]*?\]\](?=,aliases:|\})/g;

function patchChunks(transform) {
	for (const [filename, asset] of Object.entries(manifest)) {
		if (asset.type !== "chunk") continue;
		const path = join(uiDir, filename);
		const js = transform(readFileSync(path, "utf8"), filename);
		writeFileSync(path, js);
		asset.sha256 = sha256(js);
	}
}

function patchIcons() {
	const pendingIcons = new Set(Object.keys(providerIcons));
	patchChunks((js, filename) =>
		js.replace(iconDefinition, (_, name) => {
			if (!Object.hasOwn(providerIcons, name)) throw new Error(`${filename}: no Tangled icon for ${name}`);
			const svg = icon(providerIcons[name]);
			const paths = [...svg.matchAll(/<path( fill-rule="evenodd")? d="([^"]+)"\/>/g)];
			if (!paths.length) throw new Error(`${providerIcons[name]}: no icon paths`);
			const nodes = paths.map(([, evenodd, d], index) => ["path", {
				d,
				fill: "currentColor",
				stroke: "none",
				...(evenodd ? { fillRule: "evenodd" } : {}),
				key: index,
			}]);
			pendingIcons.delete(name);
			return `{name:${JSON.stringify(name)},size:16,node:${JSON.stringify(nodes)}`;
		}),
	);
	if (pendingIcons.size) throw new Error(`${uiDir}: missing icon definitions for ${[...pendingIcons].join(", ")}`);
}

function patchTheme() {
	patch(join(pdsDir, "dist/mailer/index.js"), [
		["logoUrl: branding.logo ?? DEFAULT_LOGO_URL,", "logoUrl: process.env.PDS_EMAIL_LOGO_URL ?? branding.logo ?? DEFAULT_LOGO_URL,"],
		["markUrl: branding.logo ?? DEFAULT_MARK_URL,", "markUrl: process.env.PDS_EMAIL_LOGO_URL ?? branding.logo ?? DEFAULT_MARK_URL,"],
	]);

	patch(join(providerDir, "oauth-provider.js"), [["ttl: 600e3", "ttl: 1e3"]], { all: true });

	patch(join(providerDir, "lib/csp/index.js"), [["    'default-src',\n", "    'default-src',\n    'font-src',\n"]]);
	patch(join(providerDir, "router/assets/assets.js"), [
		[`'connect-src': ["'self'"],`, `'connect-src': ["'self'"],\n    'font-src': ["'self'"],`],
	]);
	patch(join(providerDir, "router/assets/assets.js"), [["'img-src': ['https:'],", "'img-src': ['https:', 'data:'],"]]);
	patch(join(providerDir, "router/assets/assets-manifest.js"), [
		["[null, 'document', 'style', 'script']", "[null, 'document', 'style', 'script', 'font']"],
		["'public, max-age=31536000, immutable'", "'no-cache'"],
	]);

	const styles = Object.entries(manifest).filter(([, asset]) => asset.mime === "text/css");
	if (styles.length === 0) throw new Error(`${uiManifestPath}: no stylesheet in manifest`);

	const theme = readFileSync(themePath, "utf8").replace(
		/url\("tangled-icon:([a-z-]+)"\)/g,
		(_, name) => 'url("data:image/svg+xml,' + encodeURIComponent(icon(name)) + '")',
	);
	for (const [filename, asset] of styles) {
		if (asset.data) throw new Error(`${filename}: inlined in manifest`);
		const css = patch(
			join(uiDir, filename),
			[
				["--radius:.625rem", "--radius:.5rem"],
				["calc(var(--radius) + 4px)", "var(--radius)"],
				["calc(var(--radius) - 2px)", "var(--radius)"],
				["calc(var(--radius) - 4px)", "var(--radius)"],
			],
			{ all: true, append: theme },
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
	patchChunks((js) => {
		scripts.forEach(([pattern, replacement], i) => {
			js = js.replace(pattern, (...match) => {
				hits[i]++;
				return replacement.replace(/\$(\d)/g, (_, n) => match[n]);
			});
		});
		return js;
	});
	scripts.forEach(([pattern], i) => {
		if (hits[i] === 0) throw new Error(`${uiDir}: ${pattern} not found`);
	});

	const font = basename(fontPath);
	copyFileSync(fontPath, join(uiDir, font));
	manifest[font] = { type: "asset", mime: "font/woff2", sha256: sha256(readFileSync(fontPath)) };
}

if (themePath) patchTheme();
else patchIcons();
writeFileSync(uiManifestPath, JSON.stringify(manifest));
