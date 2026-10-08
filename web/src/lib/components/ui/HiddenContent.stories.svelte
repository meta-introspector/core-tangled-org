<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { fn } from "storybook/test";
	import HiddenContent from "$lib/components/ui/HiddenContent.svelte";

	const { Story } = defineMeta({
		title: "UI/HiddenContent",
		component: HiddenContent,
		tags: ["autodocs"],
		args: {
			message: "This account has been flagged."
		}
	});
</script>

<Story name="Soft hidden" args={{ action: { label: "Show anyway", onclick: fn() } }} />

<Story name="Hidden" args={{ message: "This account has been hidden by moderators." }} />

<Story name="Narrow" asChild>
	<div class="w-56">
		<HiddenContent
			message="This account has been flagged."
			action={{ label: "Show anyway", onclick: () => {} }}
		/>
	</div>
</Story>
