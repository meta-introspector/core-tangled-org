<script lang="ts">
	import { resolve } from "$app/paths";
	import CheckCheck from "$icon/check-check";
	import Download from "$icon/download";
	import type { GitHubAccount, GitHubRepo } from "$lib/github";
	import type { Draft } from "./gitHubImportState.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import FormStep from "$lib/components/ui/FormStep.svelte";
	import { plural } from "$lib/format";
	import RepoConfig from "./RepoConfig.svelte";
	import RepoRow from "./RepoRow.svelte";
	import { isMigratable } from "./gitHubImportState.svelte";
	import { isMigrateDisabled, isRepoSelectGated } from "./stepGating";

	interface Props {
		number: number;
		account: GitHubAccount | null;
		authorized?: boolean;
		repos: GitHubRepo[];
		drafts: Record<number, Draft>;
		expanded: Set<number>;
		allSelected: boolean;
		migratableCount: number;
		knotOptions: readonly string[];
		disabled: boolean;
		onSelectAll: (checked: boolean) => void;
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
		allSelected,
		migratableCount,
		knotOptions,
		disabled,
		onSelectAll,
		onSelectRepo,
		onToggleExpand,
		onUpdateDraft,
		onMigrate
	}: Props = $props();

	const stepDisabled = $derived(isRepoSelectGated({ account, authorized, disabled }));
	const migrateDisabled = $derived(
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
	description="Pick the repositories to migrate. Expand one to change its name, description, or knot."
	class={stepDisabled ? "pointer-events-none opacity-50" : undefined}
>
	{#if account && repos.length}
		<button
			type="button"
			class="mb-xs flex cursor-pointer items-center gap-2xs typography-paragraph-small text-foreground-default disabled:pointer-events-none disabled:opacity-50"
			disabled={stepDisabled}
			onclick={() => onSelectAll(!allSelected)}
		>
			<CheckCheck class="size-4" aria-hidden="true" />
			Select all repositories
		</button>
	{/if}
	{#if account}
		<div class="rounded-md border border-border-default">
			{#each repos as repo (repo.id)}
				{@const draft = drafts[repo.id]}
				{@const locked = stepDisabled || !isMigratable(draft.migration)}
				<RepoRow
					{repo}
					selected={draft.selected}
					disabled={locked}
					expanded={expanded.has(repo.id)}
					knotLabel={draft.knot && (draft.selected || draft.migration.status !== "idle")
						? draft.knot
						: undefined}
					onToggle={() => onSelectRepo(repo.id, !draft.selected)}
					onExpand={() => onToggleExpand(repo.id)}
					language={repo.language ?? undefined}
					stars={repo.stars ?? undefined}
					issues={repo.issues ?? undefined}
					forks={repo.forks ?? undefined}
					updatedAt={repo.updatedAt ?? undefined}
				>
					{#snippet body()}
						<RepoConfig
							name={draft.name}
							description={draft.description}
							knots={[...knotOptions]}
							knot={draft.knot}
							onName={(v) => onUpdateDraft(repo.id, { name: v })}
							onDescription={(v) => onUpdateDraft(repo.id, { description: v })}
							onKnot={(v) => onUpdateDraft(repo.id, { knot: v })}
							disabled={locked}
						/>
					{/snippet}
				</RepoRow>
			{:else}
				<p class="p-sm typography-paragraph-small text-foreground-muted">
					No public repositories found.
				</p>
			{/each}
		</div>
	{:else}
		<p class="typography-paragraph-small text-foreground-muted">
			No repositories yet, connect your account first.
		</p>
	{/if}
	{#if knotOptions.length === 0}
		<p class="mt-sm typography-paragraph-small text-foreground-muted">
			No knots are available yet. <a class="underline" href={resolve("/settings/knots")}
				>Manage your knots</a
			>.
		</p>
	{/if}
	<div class="mt-md flex justify-end">
		<Button variant="primary" icon={Download} disabled={migrateDisabled} onclick={onMigrate}>
			{migratableCount === 0
				? "Migrate repositories"
				: `Migrate ${migratableCount} ${plural(migratableCount, "repository", "repositories")}`}
		</Button>
	</div>
</FormStep>
