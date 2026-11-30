// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

// @ts-check
import { fileURLToPath } from "node:url";
import { defineConfig } from "astro/config";
import mdx from "@astrojs/mdx";
import { satteri } from "@astrojs/markdown-satteri";
import sitemap from "@astrojs/sitemap";
import svelte from "@astrojs/svelte";
import tailwindcss from "@tailwindcss/vite";
import Icons from "unplugin-icons/vite";
import { FileSystemIconLoader } from "unplugin-icons/loaders";
import { dashes } from "./src/dashes.mjs";
import { tangledDark, tangledLight } from "./src/tangled.theme.mjs";
import { fontsBase } from "../web/src/fontsBase.mjs";

// the ui components are shared with the web app, imported straight from its
// source rather than published as a package
const webLib = fileURLToPath(new URL("../web/src/lib", import.meta.url));
const iconDir = fileURLToPath(new URL("../icons/svg", import.meta.url));
const base = "/blog";

export default defineConfig({
	site: "https://tangled.org",
	// served at tangled.org/blog from the pages project. the build lands in
	// dist/blog because pages matches files against the full request path
	base,
	outDir: "./dist/blog",
	trailingSlash: "ignore",
	// mdx after svelte, so posts can import the blog's svelte diagrams
	integrations: [svelte(), mdx(), sitemap({ filter: (page) => !page.endsWith("/404/") })],
	// it floats over the page being tested, and the blog has no islands to inspect
	devToolbar: { enabled: false },
	markdown: {
		shikiConfig: {
			themes: { light: tangledLight, dark: tangledDark },
			defaultColor: false,
		},
		// satteri, astro's default processor, but with tangled's dashes (src/dashes.mjs)
		// in place of its own
		processor: satteri({
			features: { smartPunctuation: { dashes: false } },
			mdastPlugins: [dashes],
		}),
	},
	vite: {
		plugins: [
			tailwindcss(),
			Icons({ compiler: "svelte", customCollections: { tangled: FileSystemIconLoader(iconDir) } }),
			fontsBase(base),
		],
		// web/tsconfig.json extends .svelte-kit/tsconfig.json, which only exists
		// after `svelte-kit sync`. pointing vite at the blog's own tsconfig keeps it
		// from looking that one up for the shared .ts files ($lib/avatar)
		tsconfig: fileURLToPath(new URL("./tsconfig.json", import.meta.url)),
		resolve: {
			// same aliases the web app's components import through
			alias: {
				$lib: webLib,
				// the web app's subpath import for the same directory (web/package.json "imports")
				"#lib": webLib,
				"$icon/": "~icons/tangled/",
				// routing and the environment are sveltekit-only; components that build
				// hrefs or check for the browser import them
				"$app/paths": fileURLToPath(new URL("./src/stubs/app-paths.ts", import.meta.url)),
				"$app/env": fileURLToPath(new URL("./src/stubs/app-env.ts", import.meta.url)),
			},
			// web/ has no node_modules in the nix build: resolve the components'
			// runtime deps (and svelte itself, which must be a single copy) from here
			dedupe: ["svelte", "tailwind-variants", "tailwind-merge"],
		},
		server: {
			fs: {
				allow: [
					fileURLToPath(new URL(".", import.meta.url)),
					fileURLToPath(new URL("../web/src", import.meta.url)),
				],
			},
		},
	},
});
