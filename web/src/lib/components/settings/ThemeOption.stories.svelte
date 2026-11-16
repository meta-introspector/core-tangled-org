<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import ThemeOption from "#lib/components/settings/ThemeOption.svelte";
	import ChevronDown from "$icon/chevron-down";
	import { PRESET_NAMES } from "#lib/theme.ts";

	const { Story } = defineMeta({
		title: "Settings/ThemeOption",
		component: ThemeOption,
		tags: ["autodocs"],
		argTypes: {
			theme: { control: { type: "select" }, options: PRESET_NAMES },
			selected: { control: "boolean" }
		},
		args: { theme: "dark", selected: false, onselect: fn() }
	});
</script>

{#snippet trigger()}
	<span>Theme</span>
	<ChevronDown class="size-3.5" />
{/snippet}

<Story name="Default" />

<Story name="Selected" args={{ selected: true }} />

<Story name="In a menu" asChild>
	<Dropdown variant="button" label="Theme" menuClass="w-56" {trigger}>
		{#each PRESET_NAMES as theme (theme)}
			<ThemeOption {theme} selected={theme === "ash"} />
		{/each}
	</Dropdown>
</Story>
