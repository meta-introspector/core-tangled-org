<script lang="ts">
	import OrganizationsTab from "$lib/components/settings/tabs/OrganizationsTab.svelte";

	let { data } = $props();
</script>

<OrganizationsTab delegationDid={data.publicConfig?.delegationDid} />
