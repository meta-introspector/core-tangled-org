<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import OrganizationMembersStep from "$lib/components/organization/welcome/OrganizationMembersStep.svelte";
	import Card from "$lib/components/ui/Card.svelte";

	const { Story } = defineMeta({
		title: "Organization/OrganizationMembersStep",
		component: OrganizationMembersStep,
		tags: ["autodocs"],
		parameters: { auth: true }
	});
</script>

<Story name="Default">
	{#snippet template()}
		<div class="mx-auto w-full max-w-medium">
			<Card><OrganizationMembersStep /></Card>
		</div>
	{/snippet}
</Story>
