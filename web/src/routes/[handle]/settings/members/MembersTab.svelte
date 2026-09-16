<script lang="ts">
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import Button from "$lib/components/ui/Button.svelte";
	import User from "$lib/components/ui/User.svelte";
	import SettingsEmpty from "$lib/components/settings/SettingsEmpty.svelte";
	import SettingsHeader from "$lib/components/settings/SettingsHeader.svelte";
	import SettingsToolbar from "$lib/components/settings/SettingsToolbar.svelte";
	import SettingsList from "$lib/components/settings/SettingsList.svelte";
	import SettingsRow from "$lib/components/settings/SettingsRow.svelte";
	import { organizationMembers } from "$lib/components/profile/organization/mock";
	import type { PersonData } from "$lib/components/profile/types";
	import Plus from "$icon/plus";
	import Trash from "$icon/trash-2";

	const handle = $derived(decodeURIComponent(page.params.handle ?? ""));
	const addHref = $derived(resolve(`/${handle}/settings/members/new` as "/"));

	let members = $state<PersonData[]>([...organizationMembers]);

	const remove = (did: string) => {
		members = members.filter((member) => member.did !== did);
	};
</script>

<SettingsHeader title="Members" description="People who can act on behalf of this organization." />

<div class="flex w-full flex-col gap-4">
	<SettingsToolbar>
		{#snippet end()}
			<Button href={addHref} icon={Plus}>Add member</Button>
		{/snippet}
	</SettingsToolbar>

	{#if members.length === 0}
		<SettingsEmpty message="No members yet" />
	{:else}
		<SettingsList>
			{#each members as member (member.did)}
				<SettingsRow stack>
					{#snippet label()}
						<User handle={member.handle} did={member.did} size="regular" link />
					{/snippet}
					<Button
						variant="danger"
						size="small"
						icon={Trash}
						aria-label="Remove {member.handle}"
						onclick={() => remove(member.did)}
					>
						Remove
					</Button>
				</SettingsRow>
			{/each}
		</SettingsList>
	{/if}
</div>
