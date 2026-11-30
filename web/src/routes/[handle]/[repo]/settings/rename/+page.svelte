<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import { createAction } from "#lib/action.svelte.ts";
	import { validateRepoName } from "#lib/api/repoCreate.ts";
	import { renameRepo } from "#lib/api/repoSettings.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { sshRemote } from "#lib/cloneUrl.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import CopyButton from "#lib/components/ui/CopyButton.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import FormRow from "#lib/components/settings/FormRow.svelte";
	import FormActions from "#lib/components/settings/FormActions.svelte";
	import Pencil from "$icon/pencil";
	import Cross from "$icon/cross";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const back = $derived(`/${repo.ownerHandle}/${repo.name}/settings`);
	const origin = $derived(page.url.origin);
	const stableUrls = $derived(
		repo.repoDid
			? [
					`${origin}/${repo.repoDid}`,
					sshRemote(repo.knot, auth.currentUser?.handle, repo.repoDid)
				]
			: []
	);

	let name = $state("");
	const valid = $derived(name.trim().length > 0 && name.trim() !== repo.name);

	const rename = createAction(async () => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent) return;
		const next = validateRepoName(name.trim());
		await renameRepo(agent, data.publicConfig.bobbinUrl, repo, next);
		await goto(resolve(`/${repo.ownerHandle}/${next}/settings` as "/"), {
			refreshAll: true
		});
	});
</script>

<DrillDown
	backLabel="General"
	backHref={back}
	title="Rename repository"
	description={[
		"Existing git remotes that use the old name will break.",
		...(repo.repoDid
			? ["Use the stable, DID-based URLs below to avoid breakage on future renames."]
			: [])
	]}
>
	<ErrorAlert label={rename.error} />

	{#if stableUrls.length}
		<div class="flex w-full flex-col gap-2xs">
			{#each stableUrls as url (url)}
				<div class="flex items-center gap-xs">
					<code class="typography-monospace-regular break-all text-foreground-default">
						{url}
					</code>
					<CopyButton
						value={url}
						size="mini"
						label="Copy {url}"
						class="text-foreground-muted hover:text-foreground-default"
					/>
				</div>
			{/each}
		</div>
	{/if}

	<SettingsList padding="small">
		<FormRow label="Name" for="repo-name">
			<Input id="repo-name" bind:value={name} placeholder={repo.name} autocomplete="off" />
		</FormRow>
	</SettingsList>

	<FormActions>
		<Button href={resolve(back as "/")} icon={Cross}>Cancel</Button>
		<Button
			variant="primary"
			icon={Pencil}
			disabled={!valid}
			loading={rename.loading}
			onclick={rename.run}>Rename</Button
		>
	</FormActions>
</DrillDown>
