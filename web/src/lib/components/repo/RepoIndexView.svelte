<script lang="ts">
	import { invalidate } from "$app/navigation";
	import { untrack } from "svelte";
	import Code from "$icon/code";
	import FolderTree from "$icon/folder-tree";
	import GitBranch from "$icon/git-branch";
	import Logs from "$icon/logs";
	import Tags from "$icon/tags";
	import TriangleAlert from "$icon/triangle-alert";
	import BranchList from "#lib/components/repo/BranchList.svelte";
	import CommitList from "#lib/components/repo/CommitList.svelte";
	import EmptyRepo from "#lib/components/repo/EmptyRepo.svelte";
	import FileTree from "#lib/components/repo/FileTree.svelte";
	import LanguageList from "#lib/components/repo/LanguageList.svelte";
	import RepoSection from "#lib/components/repo/RepoSection.svelte";
	import RepoIndexSection from "#lib/components/repo/RepoIndexSection.svelte";
	import Readme from "#lib/components/repo/Readme.svelte";
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";
	import RepoIndexPanelSkeleton from "#lib/components/repo/RepoIndexPanelSkeleton.svelte";
	import RepoReadmeSkeleton from "#lib/components/repo/RepoReadmeSkeleton.svelte";
	import TagList from "#lib/components/repo/TagList.svelte";
	import RepoToolbar from "#lib/components/repo/RepoToolbar.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import type { Settled } from "#lib/api/load.ts";
	import { hasGit } from "#lib/api/gitclient.ts";
	import { retryRepoLoad } from "#lib/components/repo/retryLoad.ts";
	import { REPO_OVERVIEW, withImportAvailability } from "#lib/api/repoIndex.ts";
	import type { loadRepoIndex } from "#lib/server/repoIndex.ts";
	import type { ImportState } from "#lib/api/repo.ts";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
	import { NO_ACCESS, type RepoAccess } from "#lib/api/access.ts";
	import type { RepoInfo } from "#lib/components/repo/types.ts";

	interface Props {
		repo: RepoInfo;
		data: Settled<Awaited<ReturnType<typeof loadRepoIndex>>>;
		bobbinUrl: string;
		pipelineStatuses?: CommitStatuses;
		importStatus?: ImportState | null;
		syncing?: Promise<boolean> | boolean;
		retrySetup?: boolean;
		access?: RepoAccess | Promise<RepoAccess>;
	}

	let {
		importStatus = null,
		syncing = false,
		retrySetup,
		access = NO_ACCESS,
		pipelineStatuses,
		bobbinUrl,
		data,
		repo
	}: Props = $props();

	const base = $derived(`/${repo.ownerHandle}/${repo.name}`);
	const hasItems = (items: readonly unknown[]) => items.length > 0;
	const retryKey = $derived(`${repo.uri}/${data.ref}`);
	type Content = Awaited<ReturnType<typeof loadRepoIndex>["content"]>;
	let expiredContent = $state.raw<Content>(null);
	const attachRetry = (initial: Content) => {
		if (!retrySetup) return;
		let latest = initial;
		let retryAt = Date.now() + (latest?.retryAfter ?? 0);
		return retryRepoLoad(
			async (signal) => {
				await invalidate(REPO_OVERVIEW);
				if (signal.aborted) return;
				latest = await data.content;
				retryAt = Date.now() + (latest?.retryAfter ?? 0);
			},
			{
				notBefore: () => retryAt,
				onExpired: () => {
					expiredContent = latest;
				}
			}
		);
	};
</script>

<Pending>
	{#snippet skeleton()}
		<RepoIndexPanelSkeleton />
	{/snippet}

	{@const content = await data.content}
	{@const availability =
		content?.availability === "retrying"
			? expiredContent === content
				? "error"
				: "syncing"
			: !hasGit(repo) || !content || (content.availability !== "error" && (await syncing))
				? "syncing"
				: withImportAvailability(content.availability, importStatus)}
	{#if !hasGit(repo) || !content || availability !== "ok"}
		<Card class="relative mx-auto w-full">
			{#if availability === "syncing" || availability === "not-synced"}
				{#key retryKey}
					<div
						role="status"
						data-testid="repoOverviewSyncing"
						class="flex h-96 items-center justify-center text-center"
						{@attach () => attachRetry(untrack(() => content))}
					>
						{#if availability === "not-synced"}
							<p class="text-foreground-subtle">
								This repository hasn't been mirrored yet. Its content will appear
								here once it syncs.
							</p>
						{:else}
							<span class="flex items-center gap-2">
								<Spinner class="size-5 shrink-0" />
								This repository is still being synced...
							</span>
						{/if}
					</div>
				{/key}
			{:else if availability === "error"}
				<div
					role="alert"
					data-testid="repoOverviewError"
					class="flex h-96 items-center justify-center text-center text-foreground-danger"
				>
					<span class="flex items-center gap-xs">
						<TriangleAlert class="size-5 shrink-0" aria-hidden="true" />
						Something went wrong loading this repository. Try again in a moment.
					</span>
				</div>
			{:else if availability === "importing"}
				<div class="flex h-96 items-center justify-center text-center">
					<span class="flex items-center gap-2">
						<Spinner class="size-5 shrink-0" />
						This repository is still being imported...
					</span>
				</div>
			{:else if availability === "import-failed"}
				<div
					class="flex h-96 items-center justify-center text-center text-foreground-danger"
				>
					<div>
						<span class="flex items-center justify-center gap-2">
							<TriangleAlert class="size-5 shrink-0" aria-hidden="true" />
							The import from {repo.importSource ?? "its source"} failed.
						</span>
						<p class="mt-2 text-foreground-muted">
							Ask your knot operator for support.
						</p>
					</div>
				</div>
			{:else if availability === "empty" && hasGit(repo)}
				<EmptyRepo {repo} canPush={(await access).canPush} />
			{/if}
		</Card>
	{:else}
		<Card padding="none" class="mx-auto w-full">
			<div class="p-sm">
				<RepoToolbar
					{repo}
					ref={content.ref}
					refs={content.refs}
					totalCommits={content.totalCommits}
					totalBranches={content.totalBranches}
					totalTags={content.totalTags}
					{bobbinUrl}
				/>
			</div>
			<div
				class="grid grid-cols-1 border-t border-border-default md:grid-cols-[minmax(0,3fr)_minmax(0,2fr)]"
			>
				<RepoIndexSection
					class="pb-2 md:border-r md:border-border-default"
					title="Files"
					icon={FolderTree}
					section={content.files}
					headerClass="max-md:hidden"
					bodyClass="-mx-1.5"
					clamp
				>
					{#snippet children({ entries })}
						<FileTree
							ownerHandle={repo.ownerHandle}
							repoName={repo.name}
							ref={content.ref}
							{entries}
							clamp
						/>
					{/snippet}
				</RepoIndexSection>

				<div class="flex flex-col divide-y divide-border-default">
					<RepoIndexSection
						title="Commits"
						icon={Logs}
						href={`${base}/commits/${encodeURIComponent(content.ref)}`}
						bodyClass="-mx-1.5"
						count={content.totalCommits}
						section={content.commits}
						showLoaded={hasItems}
						desktopOnly
					>
						{#snippet children(commits)}
							<CommitList
								ownerHandle={repo.ownerHandle}
								repoName={repo.name}
								{commits}
								tagsByCommit={content.tagsByCommit}
								{pipelineStatuses}
							/>
						{/snippet}
					</RepoIndexSection>

					<RepoIndexSection
						title="Branches"
						icon={GitBranch}
						href={`${base}/branches`}
						bodyClass="-mx-1.5"
						count={content.totalBranches}
						section={content.branches}
						showLoaded={hasItems}
						desktopOnly
					>
						{#snippet children(branches)}
							<BranchList
								ownerHandle={repo.ownerHandle}
								repoName={repo.name}
								{branches}
								currentRef={content.ref}
							/>
						{/snippet}
					</RepoIndexSection>

					<RepoIndexSection
						title="Tags"
						icon={Tags}
						href={`${base}/tags`}
						bodyClass="-mx-1.5"
						count={content.totalTags}
						section={content.tags}
						showLoaded={hasItems}
						desktopOnly
					>
						{#snippet children(tags)}
							<TagList
								ownerHandle={repo.ownerHandle}
								repoName={repo.name}
								{tags}
								{repo}
							/>
						{/snippet}
					</RepoIndexSection>

					<Pending>
						{@const languages = await data.languages}
						{#if languages.length > 0}
							<RepoSection
								class="max-md:hidden"
								title="Languages"
								icon={Code}
								href={`${base}/languages`}
							>
								<LanguageList {languages} />
							</RepoSection>
						{/if}
					</Pending>
				</div>
			</div>
		</Card>
	{/if}
</Pending>

<Pending>
	{#snippet skeleton()}
		<RepoReadmeSkeleton />
	{/snippet}

	{@const content = await data.content}
	{#if !(await syncing) && content?.files.status === "loaded" && content.files.value.readme}
		<Readme
			{...content.files.value.readme}
			markup={repoMarkupContext(`${repo.ownerHandle}/${repo.name}`, content.ref)}
		/>
	{/if}
</Pending>
