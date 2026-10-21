<script lang="ts">
	import { profileIdentifier } from "#lib/api/identity.ts";
	import type { Did } from "@atcute/lexicons/syntax";
	import { refreshAll } from "$app/navigation";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { saveOrganizationProfile } from "#lib/api/orgProfile.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import ProfileSettingsForm from "#lib/components/settings/ProfileSettingsForm.svelte";
	import SettingsSection from "#lib/components/settings/SettingsSection.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import Trash from "$icon/trash-2";

	interface Props {
		identity: { did: string; handle: string };
		profile: ProfileRecord | null;
	}

	let { identity, profile }: Props = $props();

	const auth = getAuth();

	const save = async (record: ProfileRecord) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		await saveOrganizationProfile(ctx, agent, identity.did as Did, record);
		await refreshAll();
	};

	let deleteConfirmOpen = $state(false);
</script>

<ProfileSettingsForm
	organization
	did={identity.did}
	handle={identity.handle}
	{profile}
	avatarHref={`/${profileIdentifier(identity.handle, identity.did)}?tab=settings&section=avatar`}
	description="How this organization appears across Tangled."
	onsave={save}
>
	<Separator />

	<SettingsSection title="Danger zone">
		<SettingsRow
			title="Delete"
			description="Removes this organization, its member list, and its repositories."
			stack
		>
			<Button variant="danger" icon={Trash} onclick={() => (deleteConfirmOpen = true)}>
				Delete organization
			</Button>
		</SettingsRow>
	</SettingsSection>
</ProfileSettingsForm>

<ConfirmModal
	bind:open={deleteConfirmOpen}
	title="Delete organization?"
	description={`${identity.handle} and its repositories leave Tangled for good. Members keep their own accounts.`}
	confirmLabel="Delete organization"
	onconfirm={() => (deleteConfirmOpen = false)}
/>
