<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import UserProfileChrome from "#lib/components/profile/UserProfileChrome.svelte";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import {
		identity,
		profile,
		counts,
		repos,
		activity
	} from "#lib/components/profile/ProfileChrome.samples.ts";
</script>

{#snippet content()}
	<OverviewTab
		pinned={repos.slice(0, 4)}
		{activity}
		handle={identity.handle}
		actor={identity.handle}
	/>
{/snippet}

<Skeleton loading>
	<UserProfileChrome
		{identity}
		{profile}
		{counts}
		viewerVouch={null}
		networkVouches={[]}
		activeTab="overview"
		{content}
	/>
</Skeleton>
