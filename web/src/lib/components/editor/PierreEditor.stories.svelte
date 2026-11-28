<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PierreEditor from "#lib/components/editor/PierreEditor.svelte";
	import { cssSwatches } from "#lib/components/editor/cssSwatches.ts";
	import { THEME_FILENAME } from "#lib/components/strings/themeString.ts";
	import template from "#routes/settings/appearance/presets/template.css?raw";

	const { Story } = defineMeta({
		title: "Editor/PierreEditor",
		component: PierreEditor
	});
</script>

<Story
	name="Skeleton fixture"
	parameters={{ bones: { class: "w-192 bg-background-default" } }}
	args={{
		name: THEME_FILENAME,
		contents: template,
		colorSwatches: cssSwatches,
		// boneyard skips text narrower than 8px, which drops single digit line numbers
		class: "[max-height:none]! border-0! tracking-[0.25px]"
	}}
/>
