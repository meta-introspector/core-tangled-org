<script lang="ts">
	import FollowCard from "$lib/components/profile/FollowCard.svelte";
	import MemberPicker from "$lib/components/organization/MemberPicker.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import {
		organizationMembers,
		viewerIsOrganizationOwner,
		type MemberCandidate
	} from "$lib/components/profile/organization/mock";
	import type { PersonData } from "$lib/components/profile/types";
	import Search from "$icon/search";
	import UserPlus from "$icon/user-plus";

	let members = $state<PersonData[]>([...organizationMembers]);
	let query = $state("");
	let adding = $state(false);

	const results = $derived.by(() => {
		const needle = query.trim().toLowerCase();
		if (!needle) return members;
		return members.filter((member) => member.handle.toLowerCase().includes(needle));
	});

	const excludeDids = $derived(members.map((member) => member.did));

	const add = (invited: MemberCandidate[]) => {
		members = [
			...members,
			...invited.map((person) => ({
				did: person.did,
				handle: person.handle,
				description: "Organization member",
				followers: 0,
				following: 0,
				viewerFollowRkey: null,
				isSelf: false
			}))
		];
		adding = false;
	};
</script>

<section class="space-y-4">
	<h2 class="px-2 typography-heading-4 font-medium">Members</h2>

	<div class="flex items-center gap-2">
		<Input
			bind:value={query}
			iconLeft={Search}
			type="search"
			label="Search members by handle"
			placeholder="Search members by handle"
			class="min-w-0 flex-1"
		/>
		{#if viewerIsOrganizationOwner}
			<Button icon={UserPlus} class="shrink-0" onclick={() => (adding = true)}>
				Add members
			</Button>
		{/if}
	</div>

	{#if results.length === 0}
		<EmptyState message="No members match that search." />
	{:else}
		<div class="grid gap-4 md:grid-cols-2">
			{#each results as person (person.did)}
				<FollowCard {person} border background followButton={false} />
			{/each}
		</div>
	{/if}
</section>

{#if viewerIsOrganizationOwner}
	<Modal
		bind:open={adding}
		size="wide"
		title="Add members"
		description="Invite people to act on behalf of this organization."
	>
		<MemberPicker {excludeDids} onInvite={add} />
	</Modal>
{/if}
