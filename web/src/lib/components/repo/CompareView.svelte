<script lang="ts">
	import { browser } from "$app/env";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import type { Did } from "@atcute/lexicons/syntax";
	import ArrowLeft from "$icon/arrow-left";
	import ArrowLeftRight from "$icon/arrow-left-right";
	import GitPullRequestCreate from "$icon/git-pull-request-create";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { gitTarget } from "#lib/api/gitclient.ts";
	import { formatPatchUrl } from "#lib/api/knotmirror.ts";
	import { getPatchStream } from "#lib/api/patchStream.ts";
	import { comparePath, type CompareData } from "#lib/api/repoCompare.ts";
	import { loadDiff, type RepoDiffDeps, type RepoDiffSpec } from "#lib/api/repoDiff.ts";
	import { createLoad } from "#lib/action.svelte.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Select from "#lib/components/ui/Select.svelte";
	import DiffView from "#lib/components/repo/DiffView.svelte";
	import { showDiffStyle, urlDiffStyle } from "#lib/components/repo/diffStyle.svelte.ts";
	import PullCommitList from "#lib/components/repo/pulls/PullCommitList.svelte";
	import type { PullCommitSelection } from "#lib/components/repo/pulls/pullCommitSelection.ts";
	import PullCommitListHeader from "#lib/components/repo/pulls/PullCommitListHeader.svelte";
	import type { Range } from "#lib/components/ui/RangeSelector.svelte";
	import type { SelectOption } from "#lib/components/ui/selectField.ts";
	import type { GitRepoInfo } from "#lib/components/repo/types.ts";
	import { preferredDiffFold } from "#lib/components/repo/diffFold.svelte.ts";
	import { untrack } from "svelte";

	interface Props {
		repo: GitRepoInfo;
		bobbinUrl: string;
		compare: CompareData;
	}

	let { repo, bobbinUrl, compare }: Props = $props();

	const auth = getAuth();
	const repoPath = $derived(`/${repo.ownerHandle}/${repo.name}`);
	const commits = $derived(compare.commits);
	const hasChanges = $derived(!compare.error && commits.length > 0);

	const navigate = (base: string, head: string) =>
		void goto(resolve(comparePath(repoPath, base, head) as "/"), { reset: false });

	// if the user picks the ref that is on the other side, swap the two refs
	const pickBase = (ref: string) =>
		ref === compare.head ? navigate(ref, compare.base) : navigate(ref, compare.head);
	const pickHead = (ref: string) =>
		ref === compare.base ? navigate(compare.head, ref) : navigate(compare.base, ref);

	const refOptions = (other: string, otherHint: string): SelectOption[] => [
		...compare.branches.map((branch) => ({
			value: branch.name,
			hint: branch.name === other ? otherHint : branch.isDefault ? "default" : undefined,
			group: "Branches"
		})),
		...compare.tags.map((tag) => ({
			value: tag.name,
			hint: tag.name === other ? otherHint : undefined,
			group: "Tags"
		}))
	];
	const baseOptions = $derived(refOptions(compare.head, "compare"));
	const headOptions = $derived(refOptions(compare.base, "base"));

	const isBranch = (ref: string) => compare.branches.some((branch) => branch.name === ref);
	const pullHref = $derived(
		auth?.currentDid && hasChanges && isBranch(compare.base) && isBranch(compare.head)
			? `${repoPath}/pulls/new?${new URLSearchParams({ sourceBranch: compare.head, targetBranch: compare.base })}`
			: undefined
	);

	let stagedRange = $state<Range | null>(null);
	$effect(() => {
		void compare;
		stagedRange = null;
	});
	const commitRange = $derived<Range>(stagedRange ?? { start: 0, end: commits.length - 1 });
	const commitSelection = $derived<PullCommitSelection>({
		mode: "range",
		range: commitRange,
		oncommit: (range) => {
			stagedRange = range;
		}
	});

	const diffSpec = $derived<RepoDiffSpec>({
		kind: "diff",
		repo: repo.repoDid as Did,
		version: {
			// the range includes its two ends, thus the diff starts at the parent of the bottom commit
			base: commits[commitRange.end + 1]?.hash ?? compare.mergeBase,
			head: commits[commitRange.start]?.hash ?? compare.headHead
		}
	});

	const diffDeps = $derived<RepoDiffDeps>({
		ctx: createBobbinClient({ serviceUrl: bobbinUrl, fetch: globalThis.fetch }),
		git: gitTarget({ bobbinUrl }, repo, globalThis.fetch)
	});

	const diff = createLoad(async () => {
		if (!hasChanges || !diffSpec.version.base || !diffSpec.version.head) return undefined;
		return await loadDiff(diffDeps, diffSpec);
	});

	// one commit only, see PatchStream
	const patchUrl = $derived(
		hasChanges && diffSpec.version.base && commitRange.end === commitRange.start
			? formatPatchUrl(diffDeps.git.ctx.serviceUrl, {
					repo: repo.repoDid ?? "",
					from: diffSpec.version.base,
					to: diffSpec.version.head
				})
			: undefined
	);
	const patchStream = $derived(
		browser && patchUrl && untrack(preferredDiffFold) === "expanded"
			? getPatchStream(patchUrl)
			: undefined
	);

	const refSearch = {
		rich: true,
		searchPlaceholder: "Find a branch or tag…",
		emptyLabel: "No branch or tag matches"
	};
</script>

{#snippet notice(message: string, danger = false)}
	<div
		class="rounded-md border px-md py-sm typography-paragraph-small {danger
			? 'border-border-danger bg-background-danger-subtle text-foreground-danger'
			: 'border-border-default bg-background-subtle text-foreground-muted'}"
	>
		{message}
	</div>
{/snippet}

<div class="flex flex-col gap-md">
	<Card class="flex flex-col gap-sm">
		<div class="flex flex-col gap-3 sm:flex-row sm:items-end">
			<Field label="Base" class="min-w-48">
				{#snippet children({ id })}
					<Select
						{id}
						{...refSearch}
						label="Base"
						options={baseOptions}
						value={compare.base}
						placeholder={compare.base ? undefined : "Base ref"}
						onSelect={pickBase}
					/>
				{/snippet}
			</Field>
			<div class="hidden h-8 shrink-0 items-center sm:flex">
				<ArrowLeft class="size-4 text-foreground-muted" aria-hidden="true" />
			</div>
			<Field label="Compare" class="min-w-48">
				{#snippet children({ id })}
					<Select
						{id}
						{...refSearch}
						label="Compare"
						options={headOptions}
						value={compare.head}
						placeholder={compare.head ? undefined : "Compare ref"}
						onSelect={pickHead}
					/>
				{/snippet}
			</Field>
			<div class="flex h-8 items-center gap-xs sm:ml-auto">
				<Button
					variant="ghost"
					icon={ArrowLeftRight}
					disabled={!compare.base || !compare.head}
					onclick={() => navigate(compare.head, compare.base)}
				>
					Swap
				</Button>
				{#if pullHref}
					<Button
						variant="primary"
						icon={GitPullRequestCreate}
						href={resolve(pullHref as "/")}
					>
						Create pull request
					</Button>
				{/if}
			</div>
		</div>
	</Card>

	{#if compare.error}
		{@render notice(compare.error, true)}
	{:else if !compare.head}
		{@render notice("Pick a ref to compare against the base.")}
	{:else if commits.length === 0}
		{@render notice(
			compare.baseHead === compare.headHead
				? `${compare.base} and ${compare.head} point at the same commit, nothing to compare.`
				: `${compare.base} is up to date with all commits from ${compare.head}.`
		)}
	{:else}
		<Card padding="small" class="space-y-xs">
			<PullCommitListHeader {commits} selection={commitSelection} />
			<PullCommitList
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				{commits}
				selection={commitSelection}
			/>
		</Card>

		<DiffView
			deps={diffDeps}
			diff={diff.data}
			error={diff.error}
			loading={diff.loading}
			{patchUrl}
			patch={patchStream}
			treeOpen={false}
			diffStyle={urlDiffStyle()}
			onDiffStyle={showDiffStyle}
		/>
	{/if}
</div>
