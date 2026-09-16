<script lang="ts">
	import OrganizationCreationForm from "$lib/components/organization/OrganizationCreationForm.svelte";
	import Meta from "$lib/components/seo/Meta.svelte";
	import Card from "$lib/components/ui/Card.svelte";
</script>

<Meta noindex title="New organization" />

<div class="mx-auto w-full max-w-2xl px-4 py-12">
	<div class="px-6 py-2">
		<h1 class="typography-heading-4 font-bold text-foreground-default">
			Create an organization
		</h1>
		<p class="mb-1 typography-paragraph-small text-foreground-subtle">
			Organizations gather repositories and people under a shared handle.
		</p>
	</div>

	<Card padding="none">
		<OrganizationCreationForm class="p-6" />
	</Card>
</div>
