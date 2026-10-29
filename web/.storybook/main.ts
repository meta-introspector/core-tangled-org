import path from "node:path";
import type { StorybookConfig } from "@storybook/sveltekit";

const NAVIGATION_MOCK = "@storybook/sveltekit/internal/mocks/app/navigation";
const navigationShim = path.join(import.meta.dirname, "mocks/navigation.ts");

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
	viteFinal: ({ base: _base, ...config }) => ({
		...config,
		plugins: [
			{
				name: "tangled:kit3-navigation-mock",
				enforce: "pre",
				resolveId(id, importer) {
					if (id === NAVIGATION_MOCK && importer !== navigationShim)
						return navigationShim;
				}
			},
			...(config.plugins ?? [])
		]
	})
};
export default config;
