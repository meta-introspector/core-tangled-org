<script lang="ts">
	import Download from "$icon/download";
	import Meta from "$lib/components/seo/Meta.svelte";
	import GitHubImporter from "$lib/components/import/GitHubImporter.svelte";
	import MethodPicker from "$lib/components/import/MethodPicker.svelte";
	import MigrationStep, { type MigrationItem } from "$lib/components/import/MigrationStep.svelte";
	import Step from "$lib/components/import/Step.svelte";
	import StepFlow from "$lib/components/import/StepFlow.svelte";
	import UrlRepoImporter, {
		type UrlMigration
	} from "$lib/components/import/UrlRepoImporter.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import { migrationRunning } from "$lib/api/migrator";
	import { getPreferences } from "$lib/api/preferences";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();
	let source = $state<"github" | "url">("github");
	let urlMigration = $state<UrlMigration>({ status: "idle" });

	const auth = getAuth();
	const user = $derived(auth.currentUser);

	// see also, new repo form
	const knots = $derived.by(async () => {
		const did = user?.did;
		const saved = did
			? await auth
					.agentFor(did, { relogin: false })
					.then((agent) =>
						getPreferences(createBobbinClient({ serviceUrl: auth.bobbinUrl, agent }))
					)
					.then((preferences) => preferences.knots)
					.catch(() => [])
			: [];
		return [...new Set([data.publicConfig.primaryKnotHostname, ...saved].filter(Boolean))];
	});

	const urlRunning = $derived(
		urlMigration.status === "submitting" ||
			(urlMigration.status === "success" && migrationRunning(urlMigration.jobStatus))
	);
	const urlAnyFailed = $derived(
		urlMigration.status === "error" ||
			(urlMigration.status === "success" && urlMigration.jobStatus !== "completed")
	);
	const urlMigrationItems = $derived<MigrationItem[]>(
		urlMigration.status === "idle"
			? []
			: [
					{
						id: "url-migration",
						name:
							urlMigration.status === "success"
								? urlMigration.task.name
								: "Git repository",
						migration: urlMigration
					}
				]
	);
</script>

{#snippet methodStep()}
	<Step number={1} title="Method">
		<MethodPicker value={source} onSelect={(v) => (source = v)} />
	</Step>
{/snippet}

<Meta noindex title="Migrate repositories" />
<div class="mx-auto w-full max-w-wide px-4 py-12">
	<div class="flex items-center gap-2 px-6 py-2">
		<Download class="size-5" aria-hidden="true" />
		<h1 class="typography-heading-4 font-bold text-foreground-default">Migrate repositories</h1>
	</div>
	<Card padding="none" class="p-6">
		{#if source === "github"}
			<GitHubImporter
				{knots}
				migratorUrl={data.publicConfig.migratorUrl}
				method={methodStep}
			/>
		{:else}
			<StepFlow>
				{@render methodStep()}
				<Step number={2} title="Details">
					<UrlRepoImporter
						{knots}
						migratorUrl={data.publicConfig.migratorUrl}
						bind:migration={urlMigration}
					/>
				</Step>
				<MigrationStep
					number={3}
					title="Migration"
					items={urlMigrationItems}
					running={urlRunning}
					failed={urlAnyFailed}
					userHandle={user?.handle}
				/>
			</StepFlow>
		{/if}
	</Card>
</div>
