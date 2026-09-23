<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import OrganizationCreationForm from "$lib/components/organization/OrganizationCreationForm.svelte";
	import Card from "$lib/components/ui/Card.svelte";

	const { Story } = defineMeta({
		title: "Organization/OrganizationCreationForm",
		component: OrganizationCreationForm,
		tags: ["autodocs"],
		parameters: { auth: { accounts: 3 } }
	});
</script>

{#snippet page(children: import("svelte").Snippet)}
	<div class="mx-auto w-full max-w-medium">
		<div class="px-xl py-xs">
			<h1 class="typography-heading-4 font-bold text-foreground-default">
				Create an organization
			</h1>
			<p class="mb-2xs typography-paragraph-small text-foreground-subtle">
				Organizations gather repositories and people under a shared handle.
			</p>
		</div>
		<Card padding="none">{@render children()}</Card>
	</div>
{/snippet}

<Story name="Stacked">
	{#snippet template(args)}
		{#snippet form()}
			<OrganizationCreationForm {...args} class="p-xl" />
		{/snippet}
		{@render page(form)}
	{/snippet}
</Story>

<Story name="One account" parameters={{ auth: { accounts: 1 } }}>
	{#snippet template(args)}
		{#snippet form()}
			<OrganizationCreationForm {...args} class="p-xl" />
		{/snippet}
		{@render page(form)}
	{/snippet}
</Story>

<Story name="Row" args={{ layout: "row", cancelHref: "/settings/organizations" }}>
	{#snippet template(args)}
		<div class="mx-auto w-full max-w-medium p-md">
			<OrganizationCreationForm {...args} />
		</div>
	{/snippet}
</Story>
