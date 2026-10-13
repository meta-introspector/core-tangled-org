import tailwindcss from "@tailwindcss/vite";
import { sveltekit } from "@sveltejs/kit/vite";
import Icons from "unplugin-icons/vite";
import { defineConfig } from "vitest/config";
import oauthMetadata, { loopbackClientId, loopbackScope } from "./src/lib/oauth-client-metadata";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { storybookTest } from "@storybook/addon-vitest/vitest-plugin";
import { playwright } from "@vitest/browser-playwright";
const dirname =
	typeof __dirname !== "undefined" ? __dirname : path.dirname(fileURLToPath(import.meta.url));

// More info at: https://storybook.js.org/docs/next/writing-tests/integrations/vitest-addon
const devHost = process.env.VITE_DEV_HOST ?? "127.0.0.1";
const devPort = Number(process.env.VITE_DEV_PORT ?? 5173);
// docker desktop's macos file sharing never forwards inotify to the container,
// so an edit on the host lands on disk but the watcher never fires and hmr goes
// stale. polling is the only way to see those writes, and only the container
// needs it
const watch =
	process.env.VITE_WATCH_POLL === "true" ? { usePolling: true, interval: 300 } : undefined;
const allowedHosts = [
	".ts.net",
	...(process.env.VITE_ALLOWED_HOSTS?.split(",")
		.map((h) => h.trim())
		.filter(Boolean) ?? [])
];
const devRedirectUri = `http://127.0.0.1:${devPort}/oauth/callback`;
const devScope =
	process.env.VITE_OAUTH_SCOPE ??
	(process.env.VITE_OAUTH_CLIENT_ID ? oauthMetadata.scope : loopbackScope);
const devClientId = loopbackClientId(devRedirectUri, devScope);
export default defineConfig({
	plugins: [
		{
			name: "oauth-env",
			config(_config, { command }) {
				const serve = command === "serve";
				return {
					define: {
						"import.meta.env.VITE_OAUTH_CLIENT_ID": JSON.stringify(
							process.env.VITE_OAUTH_CLIENT_ID ??
								(serve ? devClientId : oauthMetadata.client_id)
						),
						"import.meta.env.VITE_OAUTH_REDIRECT_URI": JSON.stringify(
							process.env.VITE_OAUTH_REDIRECT_URI ??
								(serve ? devRedirectUri : oauthMetadata.redirect_uris[0])
						),
						"import.meta.env.VITE_OAUTH_SCOPE": JSON.stringify(
							serve ? devScope : (process.env.VITE_OAUTH_SCOPE ?? oauthMetadata.scope)
						)
					}
				};
			}
		},
		tailwindcss(),
		Icons({
			compiler: "svelte"
		}),
		sveltekit()
	],
	resolve: {
		alias: {
			"$icon/": "~icons/lucide/"
		}
	},
	worker: { format: "es" },
	server: {
		host: devHost,
		port: devPort,
		strictPort: true,
		allowedHosts,
		watch
	},
	// pierre's worker entry pulls all of shiki (300+ lang/theme chunks). left to
	// runtime discovery it triggers a re-optimize mid-page and in-flight dep
	// requests 504 silently. dev-only, the production build ignores it
	optimizeDeps: {
		include: [
			"@pierre/diffs",
			"@pierre/diffs/worker",
			"@pierre/diffs/ssr",
			"@pierre/diffs/edit"
		],
		exclude: ["@pierre/diffs/react"]
	},
	test: {
		expect: {
			requireAssertions: true
		},
		projects: [
			{
				extends: "./vite.config.ts",
				test: {
					name: "server",
					environment: "node",
					include: ["src/**/*.{test,spec}.{js,ts}", "scripts/**/*.test.ts"],
					exclude: ["src/**/*.svelte.{test,spec}.{js,ts}"]
				}
			},
			{
				extends: true,
				plugins: [
					// The plugin will run tests for the stories defined in your Storybook config
					// See options at: https://storybook.js.org/docs/next/writing-tests/integrations/vitest-addon#storybooktest
					storybookTest({
						configDir: path.join(dirname, ".storybook")
					})
				],
				// vite only crawls kit routes here, so undeclared story deps would
				// optimize mid-run and wedge chromium; sanitize-html is cjs
				optimizeDeps: {
					noDiscovery: true,
					include: ["storybook/test", "sanitize-html", "textarea-caret"]
				},
				test: {
					name: "storybook",
					browser: {
						enabled: true,
						headless: true,
						provider: playwright({}),
						instances: [
							{
								browser: "chromium"
							}
						]
					}
				}
			}
		]
	}
});
