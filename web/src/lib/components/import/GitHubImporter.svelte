<script lang="ts">
	import type { Snippet } from "svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Step from "./Step.svelte";
	import StepFlow from "./StepFlow.svelte";
	import GitHubConnectStep from "./GitHubConnectStep.svelte";
	import GitHubAuthorizeStep from "./GitHubAuthorizeStep.svelte";
	import GitHubRepoSelectStep from "./GitHubRepoSelectStep.svelte";
	import MigrationStep from "./MigrationStep.svelte";
	import { createGitHubImporter } from "./gitHubImportState.svelte";
	import { isAuthorizeGated } from "./stepGating";

	interface Props {
		knots: readonly string[] | Promise<readonly string[]>;
		migratorUrl: string;
		fetcher?: typeof fetch;
		method?: Snippet;
		prefix?: Snippet;
		migrationsNote?: string;
		onError?: (message: string) => void;
	}

	let {
		knots,
		migratorUrl,
		fetcher = fetch,
		method,
		prefix,
		migrationsNote,
		onError
	}: Props = $props();

	const importer = createGitHubImporter({
		knots: () => knots,
		migratorUrl: () => migratorUrl,
		fetcher: () => fetcher
	});

	const leadingStep = $derived(prefix ?? method);
	const firstStep = $derived(leadingStep ? 2 : 1);
	const ownError = $derived(
		importer.errorMessage ||
			(importer.connectError ? `GitHub connection failed: ${importer.connectError}` : "")
	);

	$effect(() => {
		onError?.(ownError);
	});
</script>

<div>
	{#if !onError}
		<ErrorAlert label={ownError} class="mb-5" />
	{/if}
	<StepFlow>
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
		<GitHubAuthorizeStep
			number={firstStep + 1}
			authorized={importer.authorized}
			again={importer.grantNeeded}
			disabled={isAuthorizeGated({ account: importer.account, disabled: importer.disabled })}
			onAuthorize={importer.authorize}
		/>
		<GitHubRepoSelectStep
			number={firstStep + 2}
			account={importer.account}
			authorized={importer.authorized}
			repos={importer.repos}
			drafts={importer.drafts}
			expanded={importer.expanded}
			allSelected={importer.allSelected}
			migratableCount={importer.migratable.length}
			knotOptions={importer.knotOptions}
			disabled={importer.disabled}
			onSelectAll={importer.setAll}
			onSelectRepo={importer.select}
			onToggleExpand={importer.toggleExpand}
			onUpdateDraft={importer.updateDraft}
			onMigrate={importer.migrate}
		/>
		<MigrationStep
			id="migrations"
			number={firstStep + 3}
			title="Migrations"
			disabled={!importer.account && importer.migrationItems.length === 0}
			items={importer.migrationItems}
			running={importer.anyRunning}
			failed={importer.anyFailed}
			userHandle={importer.userHandle}
			bannerNote={migrationsNote}
			onRetry={importer.retry}
			onAuthorize={importer.grantNeeded ? importer.authorize : undefined}
		/>
	</StepFlow>
</div>
