import type { StorybookConfig } from "@storybook/sveltekit";

const config: StorybookConfig = {
	stories: ["../src/**/*.stories.@(js|ts|svelte)"],
	staticDirs: ["../static"],
	addons: [
		"@storybook/addon-svelte-csf",
		"@chromatic-com/storybook",
		"@storybook/addon-vitest",
		"@storybook/addon-a11y",
		"@storybook/addon-themes",
		"@storybook/addon-docs"
	],
	framework: "@storybook/sveltekit"
};
export default config;
