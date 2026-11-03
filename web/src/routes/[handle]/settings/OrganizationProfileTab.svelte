<script lang="ts">
	import { profileIdentifier } from "#lib/api/identity.ts";
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { refreshAll } from "$app/navigation";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { saveOrganizationProfile } from "#lib/api/orgProfile.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import ProfileSettingsForm from "#lib/components/settings/ProfileSettingsForm.svelte";

	interface Props {
		identity: { did: Did; handle: Handle };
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
</script>

<ProfileSettingsForm
	organization
	did={identity.did}
	handle={identity.handle}
	{profile}
	avatarHref={`/${profileIdentifier(identity.handle, identity.did)}?tab=settings&section=avatar`}
	description="How this organization appears across Tangled."
	onsave={save}
/>
