<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ThemePicker from "#lib/components/settings/ThemePicker.svelte";

	const { Story } = defineMeta({
		title: "Settings/ThemePicker",
		component: ThemePicker,
		tags: ["autodocs"],
		argTypes: {
			value: { control: "object" }
		},
		args: { value: { system: true, light: "light", dark: "dark" } }
	});
</script>

<Story name="System" />

<Story name="System presets" args={{ value: { system: true, light: "snow", dark: "ash" } }} />

<Story name="Fixed" args={{ value: { system: false, preset: "classic-dark" } }} />
