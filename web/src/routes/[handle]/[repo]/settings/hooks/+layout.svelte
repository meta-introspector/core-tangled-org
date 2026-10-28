<script lang="ts">
	import type { LayoutProps } from "./$types";
	import { createAction } from "#lib/action.svelte.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { webhookPermissions } from "#lib/api/webhooks.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { missingPermissions } from "#lib/auth/scopes.ts";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";

	let { children, data }: LayoutProps = $props();

	const auth = getAuth();
	const agent = $derived(auth.agent);
	const repo = $derived(data.repo);
	const spindle = $derived(repo.spindle ? new URL(serviceUrlFor(repo.spindle)) : null);
	const ungranted = $derived(
		agent && spindle && !data.actAs
			? missingPermissions(agent.session.token.scope, webhookPermissions(spindle))
			: []
	);

	const reauthorize = createAction(async () => {
		const did = auth.currentDid;
		if (!did) return;
		await auth.signIn(did, location.pathname + location.search + location.hash);
	});
</script>

{#if ungranted.length > 0}
	<SettingsHeader title="Hooks" />
	<ErrorAlert label={reauthorize.error} />
	<SettingsBlock
		title="Authorize webhooks"
		description="Webhook access was added after you signed in. Sign in again to grant this repository's spindle access to webhook settings."
	>
		<Button variant="primary" loading={reauthorize.loading} onclick={reauthorize.run}>
			Sign in again
		</Button>
	</SettingsBlock>
{:else}
	{@render children()}
{/if}
