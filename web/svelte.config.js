import cloudflareAdapter from "@sveltejs/adapter-cloudflare";
import adapter from "@sveltejs/adapter-node";
import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";
import { testids } from "./scripts/testids.ts";

const useCloudflareAdapter = process.env.SVELTE_ADAPTER === "cloudflare";
const injectTestIds = process.env.E2E_TESTIDS === "true";
const wranglerConfig = process.env.WRANGLER_CONFIG ?? "wrangler.dev.jsonc";

const config = {
	preprocess: [vitePreprocess(), ...(injectTestIds ? [testids()] : [])],
	compilerOptions: {
		runes: ({ filename }) => (filename.split(/[/\\]/).includes("node_modules") ? undefined : true),
		// `await` in templates, so a page can hand a streamed promise straight to
		// <svelte:boundary pending> instead of threading {#await} through every view
		experimental: { async: true }
	},
	kit: {
		adapter: useCloudflareAdapter
			? cloudflareAdapter({
					config: wranglerConfig,
					// dev-only: serve the worker bindings locally; remoteBindings would need tokens
					platformProxy: { configPath: wranglerConfig, persist: true, remoteBindings: false }
				})
			: adapter(),
		// storybook input, not app code. eslint keeps the app from importing it
		alias: {
			$fixtures: "src/fixtures",
			$routes: "src/routes",
			$static: "static",
			$storybook: ".storybook",
			"$storybook/*": ".storybook/*"
		},
		// defaults to the build's clock, which makes every build of the same source
		// differ. the deploys pass the web tree's git hash, so it only changes with the app
		version: { name: process.env.APP_VERSION || undefined },
		paths: {
			// GFE is evil and rewrites // to /
			// so we do this to have /_app/ be at root always which means it doesnt break
			// bcz // -> / removes a depth level which makes browser try to fetch app
			// bundle that doesnt exist at that path
			relative: false
		}
	}
};

export default config;
