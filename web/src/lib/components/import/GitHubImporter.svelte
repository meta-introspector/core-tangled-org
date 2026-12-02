<script lang="ts">
	import type { Snippet } from "svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import GitHubConnectStep from "#lib/components/import/GitHubConnectStep.svelte";
	import GitHubAuthorizeStep from "#lib/components/import/GitHubAuthorizeStep.svelte";
	import OwnerStep from "#lib/components/import/OwnerStep.svelte";
	import GitHubRepoSelectStep from "#lib/components/import/GitHubRepoSelectStep.svelte";
	import MigrationStep from "#lib/components/import/MigrationStep.svelte";
	import { createGitHubImporter } from "#lib/components/import/gitHubImportState.svelte.ts";
	import { isAuthorizeGated } from "#lib/components/import/stepGating.ts";
	import type { Fetch } from "#lib/fetch.ts";

	interface Props {
		knots: readonly string[] | Promise<readonly string[]>;
		migratorUrl: string;
		canBePrivate?: boolean;
		delegationDid?: string;
		fetcher?: Fetch;
		method?: Snippet;
		prefix?: Snippet;
		onError?: (message: string) => void;
	}

	let {
		knots,
		migratorUrl,
		canBePrivate = false,
		delegationDid,
		fetcher = fetch,
		method,
		prefix,
		onError
	}: Props = $props();

	const importer = createGitHubImporter({
		knots: () => knots,
		canBePrivate: () => canBePrivate,
		migratorUrl: () => migratorUrl,
		fetcher: () => fetcher,
		delegationDid: () => delegationDid
	});

	const leadingStep = $derived(prefix ?? method);
	const firstStep = $derived(leadingStep ? 2 : 1);
	const choosesOwner = $derived(importer.owners.length > 1);
	const authorizeStep = $derived(firstStep + (choosesOwner ? 2 : 1));
	const ownError = $derived(importer.errorMessage || (importer.connectError ?? ""));

	$effect(() => {
		onError?.(ownError);
	});
</script>

<div>
	{#if !onError}
		<ErrorAlert label={ownError} class="mb-md" />
	{/if}
	{#if leadingStep}
		{@render leadingStep()}
	{/if}
	<GitHubConnectStep
		number={firstStep}
		account={importer.account}
		accountLoading={importer.accountLoading}
		connectUrl={importer.connectUrl}
		onDisconnect={importer.disconnect}
	/>
	{#if choosesOwner}
		<OwnerStep
			number={firstStep + 1}
			accounts={importer.owners}
			bind:value={importer.targetDid}
			group="github-import-owner"
			disabled={isAuthorizeGated({
				account: importer.account,
				disabled: importer.disabled || importer.authorizing
			})}
		/>
	{/if}
	<GitHubAuthorizeStep
		number={authorizeStep}
		authorized={importer.authorized}
		again={importer.grantNeeded}
		handle={choosesOwner ? importer.userHandle : undefined}
		disabled={isAuthorizeGated({ account: importer.account, disabled: importer.disabled })}
		pending={importer.authorizing}
		auto={importer.autoAuthorizes}
		failure={importer.orgGrantFailure}
		onAuthorize={importer.authorize}
	/>
	<GitHubRepoSelectStep
		number={authorizeStep + 1}
		account={importer.account}
		authorized={importer.authorized}
		repos={importer.repos}
		{canBePrivate}
		drafts={importer.drafts}
		expanded={importer.expanded}
		migratableCount={importer.migratable.length}
		knotOptions={importer.knotOptions}
		privateKnotOptions={importer.privateKnotOptions}
		disabled={importer.disabled}
		onSelectRepo={importer.select}
		onToggleExpand={importer.toggleExpand}
		onUpdateDraft={importer.updateDraft}
		submitting={importer.submitting}
		onMigrate={importer.migrate}
	/>
	<MigrationStep
		number={authorizeStep + 2}
		title="Migrations"
		disabled={!importer.account && importer.migrationItems.length === 0}
		items={importer.migrationItems}
		running={importer.anyRunning}
		submitting={importer.submitting}
		userHandle={importer.userHandle}
		onRetry={importer.retry}
		onAuthorize={importer.grantNeeded ? importer.authorize : undefined}
	/>
</div>
