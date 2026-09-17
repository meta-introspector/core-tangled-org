<script lang="ts">
	import OrganizationCreationForm from "$lib/components/organization/OrganizationCreationForm.svelte";
	import DrillDown from "$lib/components/settings/DrillDown.svelte";
</script>

<DrillDown
	backLabel="Organizations"
	backHref="/settings/organizations"
	title="Create an organization"
	description="Pick a name. Your organization lives under the account you choose."
>
	<OrganizationCreationForm layout="row" cancelHref="/settings/organizations" />
</DrillDown>
