<script lang="ts">
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import ReportItems from "#lib/components/moderation/ReportItems.svelte";
	import { createReporting } from "#lib/components/moderation/reporting.svelte.ts";
	import CopyMenuItem from "#lib/components/ui/CopyMenuItem.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";

	let {
		identity,
		buttonVariant = "ghost"
	}: {
		identity: { did: Did; handle: Handle };
		buttonVariant?: "default" | "ghost";
	} = $props();

	const reporting = createReporting();
</script>

<MoreMenu label={`More actions for @${identity.handle}`} {buttonVariant}>
	<CopyMenuItem value={identity.handle} label="Copy handle" />
	<CopyMenuItem value={identity.did} label="Copy DID" />
	{#if reporting.canReport(identity.did)}
		<Separator />
		<ReportItems authorDid={identity.did} authorHandle={identity.handle} />
	{/if}
</MoreMenu>
