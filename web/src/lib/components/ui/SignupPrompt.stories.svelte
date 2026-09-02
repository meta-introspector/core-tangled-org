<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SignupPrompt from "$lib/components/ui/SignupPrompt.svelte";

	const { Story } = defineMeta({
		title: "UI/SignupPrompt",
		component: SignupPrompt,
		tags: ["autodocs"],
		args: { message: "to add to the discussion" }
	});
</script>

<Story name="Default" />
<Story name="Custom message" args={{ message: "to open an issue" }} />
