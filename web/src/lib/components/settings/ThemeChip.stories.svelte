<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ThemeChip from "#lib/components/settings/ThemeChip.svelte";
	import { THEMES, themeLabel } from "#lib/theme.ts";

	const { Story } = defineMeta({
		title: "Settings/ThemeChip",
		component: ThemeChip,
		tags: ["autodocs"],
		argTypes: {
			theme: { control: { type: "select" }, options: THEMES }
		},
		args: { theme: "dark" }
	});
</script>

<Story name="Default" />

<Story name="System" args={{ theme: "auto" }} />

<Story name="All themes" asChild>
	<div class="flex flex-col gap-xs">
		{#each THEMES as theme (theme)}
			<div class="flex items-center gap-xs typography-paragraph-small">
				<ThemeChip {theme} />
				{themeLabel(theme)}
			</div>
		{/each}
	</div>
</Story>
