<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import OrganizationRepositoryStep from "$lib/components/organization/welcome/OrganizationRepositoryStep.svelte";
	import { organizationRepoSuggestions } from "$lib/components/profile/organization/mock";
	import Card from "$lib/components/ui/Card.svelte";

	const { Story } = defineMeta({
		title: "Organization/OrganizationRepositoryStep",
		component: OrganizationRepositoryStep,
		tags: ["autodocs"],
		parameters: { auth: true },
		args: { suggestions: organizationRepoSuggestions, queued: [] }
	});
</script>

<Story name="Default">
	{#snippet template(args)}
		<div class="mx-auto w-full max-w-2xl">
			<Card><OrganizationRepositoryStep {...args} /></Card>
		</div>
	{/snippet}
</Story>

<Story name="Queued" args={{ queued: ["core"] }}>
	{#snippet template(args)}
		<div class="mx-auto w-full max-w-2xl">
			<Card><OrganizationRepositoryStep {...args} /></Card>
		</div>
	{/snippet}
</Story>
