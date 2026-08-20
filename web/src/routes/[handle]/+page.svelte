<script lang="ts">
	import OverviewTab from "$lib/components/profile/tabs/OverviewTab.svelte";
	import PeopleTab from "$lib/components/profile/tabs/PeopleTab.svelte";
	import RepoListTab from "$lib/components/profile/tabs/RepoListTab.svelte";
	import StarredTab from "$lib/components/profile/tabs/StarredTab.svelte";
	import StringListTab from "$lib/components/profile/tabs/StringListTab.svelte";
	import VouchTab from "$lib/components/profile/tabs/VouchTab.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

{#if data.tab === "overview"}
	<Pending>
		{@const identity = await data.identity}
		<OverviewTab pinned={await data.overview.pinned} handle={identity.handle} />
	</Pending>
{:else if data.tab === "repos"}
	<Pending>
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<RepoListTab
			initial={await data.repos}
			total={counts.repos}
			did={identity.did}
			handle={identity.handle}
		/>
	</Pending>
{:else if data.tab === "starred"}
	<Pending>
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<StarredTab initial={await data.stars} total={counts.stars} did={identity.did} />
	</Pending>
{:else if data.tab === "strings"}
	<Pending>
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<StringListTab
			initial={await data.strings}
			total={counts.strings}
			did={identity.did}
			handle={identity.handle}
		/>
	</Pending>
{:else if data.tab === "followers"}
	<Pending>
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<PeopleTab
			initial={await data.people}
			total={counts.followers}
			did={identity.did}
			direction="followers"
			title="Followers"
			emptyMessage="No followers yet."
		/>
	</Pending>
{:else if data.tab === "following"}
	<Pending>
		{@const identity = await data.identity}
		{@const counts = await data.counts}
		<PeopleTab
			initial={await data.people}
			total={counts.following}
			did={identity.did}
			direction="following"
			title="Following"
			emptyMessage="Not following anyone yet."
		/>
	</Pending>
{:else if data.tab === "vouches"}
	<Pending>
		{@const identity = await data.identity}
		<VouchTab did={identity.did} isSelf={await data.isSelf} profileHandle={identity.handle} />
	</Pending>
{/if}
