import path from "node:path";
import type { StorybookConfig } from "@storybook/sveltekit";
import type { PluginOption } from "vite";

const NAVIGATION_MOCK = "@storybook/sveltekit/internal/mocks/app/navigation";
const navigationShim = path.join(import.meta.dirname, "mocks/navigation.ts");

async function withoutKitDevServer(option: PluginOption): Promise<PluginOption> {
	const plugin = await option;
	if (Array.isArray(plugin)) return Promise.all(plugin.map(withoutKitDevServer));
	if (plugin && plugin.name === "vite-plugin-sveltekit-setup")
		return { ...plugin, configureServer: undefined };
	return plugin;
}

const config: StorybookConfig = {
	stories: ["../src/**/*.stories.@(js|ts|svelte)"],
	staticDirs: ["../static"],
	addons: [
		"@storybook/addon-svelte-csf",
		"@storybook/addon-vitest",
		"@storybook/addon-a11y",
		"@storybook/addon-themes",
		"@storybook/addon-docs"
	],
	framework: "@storybook/sveltekit",
	// the framework aliases $app/navigation to its own mock; route that through
	// mocks/navigation.ts, which fills in the kit 3 exports the mock lacks
	viteFinal: async ({ base: _base, ...config }) => ({
		...config,
		server: {
			...config.server,
			hmr: {
				...(typeof config.server?.hmr === "object" ? config.server.hmr : {}),
				overlay: false
			}
		},
		plugins: [
			{
				name: "tangled:kit3-navigation-mock",
				enforce: "pre",
				resolveId(id, importer) {
					if (id === NAVIGATION_MOCK && importer !== navigationShim)
						return navigationShim;
				}
			},
			await withoutKitDevServer(config.plugins ?? [])
		]
	})
};
export default config;
