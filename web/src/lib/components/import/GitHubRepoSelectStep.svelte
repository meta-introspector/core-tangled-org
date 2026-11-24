<script lang="ts">
	import { resolve } from "$app/paths";
	import Download from "$icon/download";
	import Lock from "$icon/lock";
	import Fuse from "fuse.js";
	import type { GitHubAccount, GitHubRepo } from "#lib/github.ts";
	import type { Draft } from "#lib/components/import/gitHubImportState.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import FormStep from "#lib/components/ui/FormStep.svelte";
	import SelectionTable from "#lib/components/ui/SelectionTable.svelte";
	import { plural } from "#lib/format.ts";
	import RepoRow, { repoTableGrid } from "#lib/components/import/RepoRow.svelte";
	import { isMigratable } from "#lib/components/import/gitHubImportState.svelte.ts";
	import { isMigrateDisabled, isRepoSelectGated } from "#lib/components/import/stepGating.ts";

	interface Props {
		number: number;
		account: GitHubAccount | null;
		authorized?: boolean;
		repos: GitHubRepo[];
		drafts: Record<number, Draft>;
		expanded: Set<number>;
		migratableCount: number;
		knotOptions: readonly string[];
		disabled: boolean;
		submitting?: boolean;
		onSelectRepo: (id: number, checked: boolean) => void;
		onToggleExpand: (id: number) => void;
		onUpdateDraft: (id: number, patch: Partial<Draft>) => void;
		onMigrate: () => void;
	}

	let {
		number,
		account,
		authorized = false,
		repos,
		drafts,
		expanded,
		migratableCount,
		knotOptions,
		disabled,
		submitting = false,
		onSelectRepo,
		onToggleExpand,
		onUpdateDraft,
		onMigrate
	}: Props = $props();

	// matches the edited name and description, not just what github reported
	const fuse = $derived(
		new Fuse(
			repos.map((repo) => ({
				repo,
				name: drafts[repo.id]?.name ?? repo.name,
				description: drafts[repo.id]?.description ?? repo.description ?? ""
			})),
			{
				keys: [{ name: "name", weight: 2 }, "description"],
				threshold: 0.4,
				ignoreLocation: true
			}
		)
	);
	const search = (_: readonly GitHubRepo[], query: string) =>
		fuse.search(query).map((result) => result.item.repo);

	const getSelected = () =>
		repos.filter((repo) => drafts[repo.id]?.selected).map((repo) => String(repo.id));
	const setSelected = (next: string[]) => {
		const chosen = new Set(next);
		for (const repo of repos) {
			const checked = chosen.has(String(repo.id));
			if (checked !== (drafts[repo.id]?.selected ?? false)) onSelectRepo(repo.id, checked);
		}
	};

	const madePublic = $derived(
		repos.filter(
			(repo) =>
				repo.private &&
				drafts[repo.id]?.selected &&
				drafts[repo.id]?.visibility === "public" &&
				isMigratable(drafts[repo.id]?.migration)
		).length
	);

	const stepDisabled = $derived(isRepoSelectGated({ account, authorized, disabled }));
	const editsPending = $derived(
		repos.some((repo) => drafts[repo.id]?.selected && expanded.has(repo.id))
	);
	const migrateDisabled = $derived(
		editsPending ||
			isMigrateDisabled({
				account,
				authorized,
				migratableCount,
				knotCount: knotOptions.length,
				disabled
			})
	);
</script>

<FormStep
	step={number}
	title="Choose repositories"
	description="Pick the repositories to migrate. Edit one to change its name, description, knot, or visibility."
	disabled={stepDisabled}
>
	{#if account}
		<SelectionTable
			items={repos}
			bind:selected={getSelected, setSelected}
			key={(repo) => String(repo.id)}
			label={(repo) => repo.fullName}
			grid={repoTableGrid}
			searchSpan="md:col-span-5"
			noun="repositories"
			disabled={stepDisabled}
			{search}
			locked={(repo) => !isMigratable(drafts[repo.id]?.migration)}
			editing={(repo) => expanded.has(repo.id)}
		>
			{#snippet header()}
				<span>Name</span>
				<span class="hidden md:block"></span>
				<span class="hidden md:block"></span>
				<span class="hidden md:block">Description</span>
				<span class="hidden md:block">Destination</span>
			{/snippet}
			{#snippet row(repo)}
				{@const draft = drafts[repo.id]}
				<RepoRow
					{repo}
					name={draft.name}
					description={draft.description}
					knot={draft.knot}
					visibility={draft.visibility}
					knots={knotOptions}
					disabled={stepDisabled || !isMigratable(draft.migration)}
					editing={expanded.has(repo.id)}
					onEdit={() => onToggleExpand(repo.id)}
					onSave={(edit) => {
						onUpdateDraft(repo.id, edit);
						onToggleExpand(repo.id);
					}}
					language={repo.language ?? undefined}
					stars={repo.stars ?? undefined}
				/>
			{/snippet}
		</SelectionTable>
	{:else}
		<p class="typography-paragraph-small text-foreground-muted">
			No repositories yet. Connect your GitHub account to list them.
		</p>
	{/if}
	{#if knotOptions.length === 0}
		<p class="mt-sm typography-paragraph-small text-foreground-muted">
			No knots are available yet. <a class="underline" href={resolve("/settings/knots")}
				>Manage your knots</a
			>.
		</p>
	{/if}
	{#if madePublic > 0}
		<p
			class="mt-md flex items-center justify-end gap-xs typography-paragraph-small text-foreground-muted"
		>
			<Lock class="size-3.5 shrink-0" aria-hidden="true" />
			{plural(
				madePublic,
				"1 private repository will be public on Tangled, and anyone can read it.",
				`${madePublic} private repositories will be public on Tangled, and anyone can read them.`
			)}
		</p>
	{/if}
	<div class="mt-md flex flex-wrap items-center justify-end gap-sm">
		{#if editsPending}
			<p class="typography-paragraph-small text-foreground-muted">
				Save repository edits before migrating.
			</p>
		{/if}
		<Button
			variant="primary"
			icon={Download}
			class="tabular-nums"
			disabled={migrateDisabled}
			loading={submitting}
			onclick={onMigrate}
		>
			{migratableCount === 0
				? "Migrate repositories"
				: `Migrate ${migratableCount} ${plural(migratableCount, "repository", "repositories")}`}
		</Button>
	</div>
</FormStep>
