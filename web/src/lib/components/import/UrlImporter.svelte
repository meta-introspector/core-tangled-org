<script lang="ts">
	import type { Snippet } from "svelte";
	import { isDid } from "@atcute/lexicons/syntax";
	import { migrationRunning } from "#lib/api/migrator.ts";
	import MigrationStep, { type MigrationItem } from "#lib/components/import/MigrationStep.svelte";
	import OwnerStep from "#lib/components/import/OwnerStep.svelte";
	import UrlRepoImporter, {
		type UrlMigration
	} from "#lib/components/import/UrlRepoImporter.svelte";
	import { createMigrationOwners } from "#lib/components/import/migrationOwners.svelte.ts";
	import FormStep from "#lib/components/ui/FormStep.svelte";
	import type { Fetch } from "#lib/fetch.ts";

	interface Props {
		knots: readonly string[] | Promise<readonly string[]>;
		migratorUrl: string;
		delegationDid?: string;
		fetcher?: Fetch;
		method?: Snippet;
		canBePrivate?: boolean;
	}

	let { knots, migratorUrl, delegationDid, fetcher, method, canBePrivate }: Props = $props();

	const ownership = createMigrationOwners(() => delegationDid);
	let migration = $state<UrlMigration>({ status: "idle" });

	const firstStep = $derived(method ? 2 : 1);
	const choosesOwner = $derived(ownership.owners.length > 1);
	const detailsStep = $derived(firstStep + (choosesOwner ? 1 : 0));
	const running = $derived(
		migration.status === "submitting" ||
			(migration.status === "success" && migrationRunning(migration.jobStatus))
	);
	const items = $derived<MigrationItem[]>(
		migration.status === "idle"
			? []
			: [
					{
						id: "url-migration",
						name:
							migration.status === "success" ? migration.task.name : "Git repository",
						private: migration.private,
						migration
					}
				]
	);
</script>

{@render method?.()}
{#if choosesOwner}
	<OwnerStep
		number={firstStep}
		accounts={ownership.owners}
		bind:value={() => ownership.target?.did ?? "", (did) => isDid(did) && ownership.select(did)}
		group="url-import-owner"
		disabled={migration.status === "submitting" || migration.status === "success"}
	/>
{/if}
<FormStep
	step={detailsStep}
	title="Details"
	description="Point at the repository and choose where it should live."
>
	<UrlRepoImporter
		{knots}
		{migratorUrl}
		{fetcher}
		{canBePrivate}
		owner={ownership.target}
		agentFor={ownership.agentFor}
		bind:migration
	/>
</FormStep>
<MigrationStep
	number={detailsStep + 1}
	title="Migration"
	{items}
	{running}
	userHandle={ownership.target?.handle}
/>
