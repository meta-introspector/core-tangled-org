<script lang="ts">
	import ReportItems from "#lib/components/moderation/ReportItems.svelte";
	import { createReporting } from "#lib/components/moderation/reporting.svelte.ts";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";

	let {
		identity,
		buttonVariant = "ghost"
	}: {
		identity: { did: string; handle: string };
		buttonVariant?: "default" | "ghost";
	} = $props();

	const reporting = createReporting();
</script>

{#if reporting.canReport(identity.did)}
	<MoreMenu label={`More actions for @${identity.handle}`} {buttonVariant}>
		<ReportItems authorDid={identity.did} authorHandle={identity.handle} />
	</MoreMenu>
{/if}
