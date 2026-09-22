<script lang="ts">
	import { getAuth } from "$lib/auth.svelte";
	import { createLoad } from "$lib/action.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import { loadProfile, saveAvatar } from "$lib/api/profileSettings";
	import AvatarForm from "$lib/components/settings/AvatarForm.svelte";

	const auth = getAuth();
	const user = $derived(auth.currentUser);

	const ctx = $derived(createBobbinClient({ serviceUrl: auth.bobbinUrl }));
	const profile = createLoad(async () => (user?.did ? loadProfile(ctx, user.did) : null));

	const save = async (image: File | null) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Your session is still loading. Try again.");
		await saveAvatar(ctx, agent, image, profile.data ?? null);
	};
</script>

<AvatarForm
	backHref="/settings"
	did={user?.did}
	handle={user?.handle}
	hasAvatar={Boolean(profile.data?.avatar)}
	error={profile.error}
	onsave={save}
/>
