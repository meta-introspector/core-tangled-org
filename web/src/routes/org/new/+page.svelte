<script lang="ts">
	import { createOrg } from "$lib/api/orgCreate";
	import Card from "$lib/components/ui/Card.svelte";
	import CreationForm, { type OrgCreationSubmit } from "$lib/components/org/CreationForm.svelte";

	let { data } = $props();

	const submit: OrgCreationSubmit = (handle, agent) =>
		createOrg(agent, handle, {
			serviceUrl: data.publicConfig.delegationUrl,
			serviceDid: data.publicConfig.delegationDid
		});
</script>

<svelte:head>
	<title>New organization &middot; Tangled</title>
</svelte:head>

<div class="mx-auto w-full max-w-2xl px-4 py-12">
	<div class="px-6 py-2">
		<h1 class="typography-heading-4 font-bold text-foreground-default">
			Create a new organization
		</h1>
		<p class="mb-1 typography-paragraph-small text-foreground-subtle">
			Organizations are delegated accounts that let a team manage repositories together.
		</p>
	</div>

	<Card padding="none">
		<CreationForm class="p-6" {submit} />
	</Card>
</div>
