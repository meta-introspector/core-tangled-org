<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import type { Did, Handle } from "@atcute/lexicons/syntax";
	import { createLoad } from "#lib/action.svelte.ts";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import { organizationHandleAgent } from "#lib/api/orgProfile.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import ChangeHandleForm from "#lib/components/settings/ChangeHandleForm.svelte";
	import Error from "#lib/components/ui/Error.svelte";

	interface Props {
		identity: { did: Did; handle: Handle };
		owner: boolean;
	}

	let { identity, owner }: Props = $props();

	const auth = getAuth();
	const agent = createLoad(async () => {
		const controller = auth.agent;
		if (!controller || !owner) return null;
		return organizationHandleAgent(controller, identity.did);
	});
</script>

{#if !owner}
	<Error size="large" label="Only owners can change the organization's handle." />
{:else if agent.error}
	<Error size="large" label={agent.error} />
{:else}
	<ChangeHandleForm
		agent={agent.data ?? null}
		did={identity.did}
		handle={identity.handle}
		backHref={`/${profileIdentifier(identity.handle, identity.did)}?tab=settings`}
		onsaved={async () => {
			await goto(resolve(`/${identity.did}?tab=settings` as "/"));
		}}
	/>
{/if}
