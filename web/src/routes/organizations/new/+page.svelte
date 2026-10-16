<script lang="ts">
	import OrganizationCreationForm from "#lib/components/organization/OrganizationCreationForm.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import Card from "#lib/components/ui/Card.svelte";
</script>

<Meta noindex title="New organization" />

<div class="mx-auto w-full max-w-medium px-md py-4xl">
	<div class="px-xl py-xs">
		<h1 class="typography-heading-4 font-bold text-foreground-default">
			Create an organization
		</h1>
		<p class="mb-2xs typography-paragraph-small text-foreground-subtle">
			Organizations gather repositories and people under a shared handle.
		</p>
	</div>

	<Card padding="none">
		<OrganizationCreationForm class="p-xl" />
	</Card>
</div>
