<script lang="ts">
	import type { Did } from "@atcute/lexicons/syntax";
	import { invalidateAll } from "$app/navigation";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import { saveOrganizationAvatar } from "$lib/api/orgProfile";
	import type { ProfileRecord } from "$lib/api/records";
	import AvatarForm from "$lib/components/settings/AvatarForm.svelte";

	interface Props {
		identity: { did: string; handle: string };
		profile: ProfileRecord | null;
	}

	let { identity, profile }: Props = $props();

	const auth = getAuth();

	const save = async (image: File | null) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		const ctx = createBobbinClient({ serviceUrl: auth.bobbinUrl });
		await saveOrganizationAvatar(ctx, agent, identity.did as Did, image, profile);
		await invalidateAll();
	};
</script>

<AvatarForm
	backHref={`/${identity.handle}?tab=settings`}
	did={identity.did}
	handle={identity.handle}
	hasAvatar={Boolean(profile?.avatar)}
	onsave={save}
/>
