<script lang="ts">
	import type { OrganizationMember } from "#lib/api/orgMembers.ts";
	import { MEMBERSHIP_ROLE_LABELS } from "#lib/api/membership.ts";
	import SelectionTable from "#lib/components/ui/SelectionTable.svelte";
	import User from "#lib/components/ui/User.svelte";

	interface Props {
		members: readonly OrganizationMember[];
		selected: string[];
		disabled?: boolean;
	}

	let { members, selected = $bindable([]), disabled = false }: Props = $props();
</script>

<SelectionTable
	items={members}
	bind:selected
	key={(member) => member.did}
	label={(member) => member.handle ?? member.did}
	grid="grid grid-cols-[auto_minmax(0,1fr)_6rem_2rem]"
	searchSpan="col-span-2"
	noun="members"
	empty="This organization has no members yet."
	{disabled}
>
	{#snippet header()}
		<span>Member</span>
		<span>Role</span>
	{/snippet}
	{#snippet row(member)}
		<span class="min-w-0">
			<User handle={member.handle ?? member.did} did={member.did} size="regular" />
		</span>
		<span class="text-foreground-muted">{MEMBERSHIP_ROLE_LABELS[member.role]}</span>
		<span></span>
	{/snippet}
</SelectionTable>
