<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ThemePicker from "#lib/components/settings/ThemePicker.svelte";
	import { THEMES } from "#lib/theme.ts";

	const { Story } = defineMeta({
		title: "Settings/ThemePicker",
		component: ThemePicker,
		tags: ["autodocs"],
		argTypes: {
			value: { control: { type: "select" }, options: THEMES }
		},
		args: { value: "auto" }
	});
</script>

<Story name="System" />

<Story name="Preset" args={{ value: "classic-dark" }} />
