<script lang="ts">
	import { resolve } from "$app/paths";
	import Meta from "#lib/components/seo/Meta.svelte";
	import GitHubImporter from "#lib/components/import/GitHubImporter.svelte";
	import MethodPicker from "#lib/components/import/MethodPicker.svelte";
	import MigrationStep, { type MigrationItem } from "#lib/components/import/MigrationStep.svelte";
	import UrlRepoImporter, {
		type UrlMigration
	} from "#lib/components/import/UrlRepoImporter.svelte";
	import BookPlus from "$icon/book-plus";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import FormStep from "#lib/components/ui/FormStep.svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { migrationRunning } from "#lib/api/migrator.ts";
	import { getPreferences } from "#lib/api/preferences.ts";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();
	let source = $state<"github" | "url">("github");
	let urlMigration = $state<UrlMigration>({ status: "idle" });

	const auth = getAuth();
	const user = $derived(auth.currentUser);
	const knots = $derived.by(async () => {
		const saved = user
			? await auth
					.agentFor(user.did, { relogin: false })
					.then((agent) =>
						getPreferences(createBobbinClient({ serviceUrl: auth.bobbinUrl, agent }))
					)
					.then((prefs) => prefs.knots)
					.catch(() => [])
			: [];
		return [
			...new Set([data.publicConfig.primaryKnotHostname ?? "", ...saved].filter(Boolean))
		];
	});

	const urlRunning = $derived(
		urlMigration.status === "submitting" ||
			(urlMigration.status === "success" && migrationRunning(urlMigration.jobStatus))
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
	<FormStep step={1} title="Method" description="Where the repository is coming from.">
		<MethodPicker value={source} onSelect={(v) => (source = v)} />
	</FormStep>
{/snippet}

<Meta noindex title="Migrate repositories" />

<div class="mx-auto flex w-full max-w-page flex-col gap-xl px-md py-4xl">
	<div class="flex flex-col gap-sm px-xl py-xs">
		<div class="flex flex-wrap items-center justify-between gap-sm">
			<h1 class="typography-heading-4 font-bold text-foreground-default">
				Migrate repositories
			</h1>
			<Button size="small" icon={BookPlus} href={resolve("/repo/new")}>New repository</Button>
		</div>
		<p class="typography-paragraph-small text-foreground-subtle">
			Bring existing repositories and their history over to Tangled. Migrations run in the
			background, so you can leave this page once they start.
		</p>
	</div>

	<Card padding="none" class="p-xl">
		{#if source === "github"}
			<GitHubImporter
				{knots}
				migratorUrl={data.publicConfig.migratorUrl}
				method={methodStep}
			/>
		{:else}
			{@render methodStep()}
			<FormStep
				step={2}
				title="Details"
				description="Point at the repository and choose where it should live."
			>
				<UrlRepoImporter
					{knots}
					migratorUrl={data.publicConfig.migratorUrl}
					bind:migration={urlMigration}
				/>
			</FormStep>
			<MigrationStep
				number={3}
				title="Migration"
				items={urlMigrationItems}
				running={urlRunning}
				userHandle={user?.handle}
			/>
		{/if}
	</Card>
</div>
