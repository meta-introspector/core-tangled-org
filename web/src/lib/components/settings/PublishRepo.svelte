<script lang="ts">
	import { refreshAll } from "$app/navigation";
	import { createAction } from "#lib/action.svelte.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import { publishRepo } from "#lib/api/repoPublication.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Error from "#lib/components/ui/Error.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";

	let {
		repo,
		bobbinUrl,
		delegationDid
	}: {
		repo: RepoInfo;
		bobbinUrl: string;
		delegationDid: string;
	} = $props();
	const auth = getAuth();
	let open = $state(false);
	const publish = createAction(async () => {
		const agent = auth.agent;
		if (!agent || auth.currentDid !== agent.sub) return;
		await publishRepo(agent, bobbinUrl, repo, {
			ownerDid: didOf(repo.ownerDid),
			delegationDid
		});
		open = false;
		await refreshAll();
	});
</script>

<SettingsRow title="Visibility" description="This repository is private." stack>
	<Button variant="danger" loading={publish.loading} onclick={() => (open = true)}
		>Make public</Button
	>
</SettingsRow>
{#if !open}<Error label={publish.error} />{/if}

<Modal
	bind:open
	title="Make this repository public?"
	description="Anyone will be able to read this repository and its full history, git and social data both. That includes deleted issues and comments, and earlier versions of edited content."
>
	<p class="px-3xs text-foreground-muted">This cannot be undone.</p>
	<Error label={publish.error} />
	{#snippet footer()}
		<Button class="flex-1" disabled={publish.loading} onclick={() => (open = false)}
			>Cancel</Button
		>
		<Button
			class="flex-1"
			variant="destructive"
			loading={publish.loading}
			onclick={publish.run}
		>
			{publish.error ? "Retry" : "Make public"}
		</Button>
	{/snippet}
</Modal>
