// @ts-check
import { fileURLToPath } from "node:url";
import { defineConfig } from "astro/config";
import svelte from "@astrojs/svelte";
import tailwindcss from "@tailwindcss/vite";
import Icons from "unplugin-icons/vite";

// the ui components are shared with the web app, imported straight from its
// source rather than published as a package
const webLib = fileURLToPath(new URL("../web/src/lib", import.meta.url));

export default defineConfig({
	site: "https://blog.tangled.org",
	trailingSlash: "ignore",
	integrations: [svelte()],
	// it floats over the page being tested, and the blog has no islands to inspect
	devToolbar: { enabled: false },
	markdown: {
		// same palettes as the web app's syntax tokens; global.css switches
		// between them with the web app's dark variant
		shikiConfig: {
			themes: { light: "catppuccin-latte", dark: "catppuccin-macchiato" },
			defaultColor: false,
		},
	},
	vite: {
		plugins: [tailwindcss(), Icons({ compiler: "svelte" })],
		// web/tsconfig.json extends .svelte-kit/tsconfig.json, which only exists
		// after `svelte-kit sync`. a string tsconfigRaw keeps esbuild from looking
		// it up for the shared .ts files ($lib/avatar)
		esbuild: { tsconfigRaw: '{"compilerOptions":{"verbatimModuleSyntax":true}}' },
		resolve: {
			// same aliases the web app's components import through
			alias: {
				$lib: webLib,
				"$icon/": "~icons/lucide/",
				// routing is sveltekit-only; components that build hrefs import it
				"$app/paths": fileURLToPath(new URL("./src/stubs/app-paths.ts", import.meta.url)),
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
