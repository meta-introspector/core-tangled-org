<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { getAuth } from "#lib/auth.svelte.ts";
	import ChangeHandleForm from "#lib/components/settings/ChangeHandleForm.svelte";

	const auth = getAuth();
</script>

<ChangeHandleForm
	agent={auth.agent}
	did={auth.currentDid}
	handle={auth.currentUser?.handle}
	backHref="/settings"
	onsaved={async (handle) => {
		auth.adoptHandle(handle);
		await goto(resolve("/settings"));
	}}
/>
