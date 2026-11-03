<script lang="ts">
	import { profileIdentifier } from "#lib/api/identity.ts";
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { refreshAll } from "$app/navigation";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { saveOrganizationAvatar } from "#lib/api/orgProfile.ts";
	import type { ProfileRecord } from "#lib/api/records.ts";
	import AvatarForm from "#lib/components/settings/AvatarForm.svelte";

	interface Props {
		identity: { did: Did; handle: Handle };
		profile: ProfileRecord | null;
	}

	let { identity, profile }: Props = $props();

	const auth = getAuth();

	const save = async (image: File | null) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		await saveOrganizationAvatar(ctx, agent, identity.did as Did, image, profile);
		await refreshAll();
	};
</script>

<AvatarForm
	backHref={`/${profileIdentifier(identity.handle, identity.did)}?tab=settings`}
	did={identity.did}
	handle={identity.handle}
	hasAvatar={Boolean(profile?.avatar)}
	onsave={save}
/>
