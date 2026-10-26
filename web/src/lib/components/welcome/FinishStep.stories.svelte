<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import FinishStep from "#lib/components/welcome/FinishStep.svelte";

	const { Story } = defineMeta({
		title: "Welcome/FinishStep",
		component: FinishStep,
		tags: ["autodocs"]
	});
</script>

<Story name="Default" />

<Story name="After a migration" args={{ migrated: 3 }} />
