<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import StringCard from "#lib/components/profile/StringCard.svelte";
	import { entry } from "#lib/components/profile/StringCard.samples.ts";

	const { Story } = defineMeta({
		title: "Profile/StringCard",
		component: StringCard,
		tags: ["autodocs"],
		argTypes: {
			border: { control: "boolean" },
			background: { control: "boolean" }
		},
		args: {
			entry,
			border: true,
			background: true
		}
	});
</script>

<Story name="Default" />
<Story name="Plain" args={{ border: false, background: false }} />
