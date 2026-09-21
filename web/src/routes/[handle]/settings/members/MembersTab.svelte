<script lang="ts">
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import Button from "$lib/components/ui/Button.svelte";
	import ConfirmModal from "$lib/components/ui/ConfirmModal.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import User from "$lib/components/ui/User.svelte";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "$lib/components/settings/SettingsHeader.svelte";
	import SettingsToolbar from "$lib/components/settings/SettingsToolbar.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import { organizationMembers } from "$lib/components/profile/organization/mock";
	import type { PersonData } from "$lib/components/profile/types";
	import Plus from "$icon/plus";
	import Search from "$icon/search";
	import Trash from "$icon/trash-2";

	const handle = $derived(decodeURIComponent(page.params.handle ?? ""));
	const addHref = $derived(resolve(`/${handle}/settings/members/new` as "/"));

	let members = $state<PersonData[]>([...organizationMembers]);
	let query = $state("");
	const filtered = $derived(
		members.filter((member) => member.handle.toLowerCase().includes(query.trim().toLowerCase()))
	);

	let removeConfirmOpen = $state(false);
	let memberPendingRemoval = $state<PersonData | null>(null);

	const confirmRemove = (member: PersonData) => {
		memberPendingRemoval = member;
		removeConfirmOpen = true;
	};

	const removeSelected = () => {
		const pending = memberPendingRemoval;
		if (!pending) return;
		members = members.filter((member) => member.did !== pending.did);
		memberPendingRemoval = null;
		removeConfirmOpen = false;
	};
</script>

<SettingsHeader title="Members" description="People who can act on behalf of this organization." />

<div class="flex w-full flex-col gap-4">
	<SettingsToolbar>
		{#snippet start()}
			<Input
				bind:value={query}
				type="search"
				label="Search members"
				placeholder="Search members"
				iconLeft={Search}
				class="min-w-0 flex-1"
			/>
		{/snippet}
		{#snippet end()}
			<Button href={addHref} icon={Plus}>Add member</Button>
		{/snippet}
	</SettingsToolbar>

	{#if members.length === 0}
		<SettingsEmpty message="No members yet" />
	{:else if filtered.length === 0}
		<SettingsEmpty message="No member matches your search" />
	{:else}
		<SettingsList>
			{#each filtered as member (member.did)}
				<SettingsRow>
					{#snippet label()}
						<User handle={member.handle} did={member.did} size="regular" link />
					{/snippet}
					<MoreMenu label={`More actions for ${member.handle}`}>
						<DropdownItem danger icon={Trash} onclick={() => confirmRemove(member)}>
							Remove
						</DropdownItem>
					</MoreMenu>
				</SettingsRow>
			{/each}
		</SettingsList>
	{/if}
</div>

<ConfirmModal
	bind:open={removeConfirmOpen}
	title="Remove member?"
	description={memberPendingRemoval
		? `${memberPendingRemoval.handle} will lose access to the repositories of this organization. An owner has to invite them back.`
		: undefined}
	confirmLabel="Remove"
	onconfirm={removeSelected}
/>
