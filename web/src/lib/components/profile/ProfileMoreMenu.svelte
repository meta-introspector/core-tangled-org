<script lang="ts">
	import { resolve } from "$app/paths";
	import Rss from "$icon/rss";
	import ReportItems from "$lib/components/moderation/ReportItems.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";

	let {
		identity,
		buttonVariant = "ghost",
		insetShadow = false
	}: {
		identity: { did: string; handle: string };
		buttonVariant?: "default" | "ghost";
		insetShadow?: boolean;
	} = $props();
</script>

<MoreMenu label={`More actions for @${identity.handle}`} {buttonVariant} {insetShadow}>
	<DropdownItem icon={Rss} href={resolve(`/${identity.handle}/feed.atom` as "/")}>
		Atom feed
	</DropdownItem>
	<ReportItems authorDid={identity.did} authorHandle={identity.handle} />
</MoreMenu>
