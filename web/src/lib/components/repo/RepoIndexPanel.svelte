<script module lang="ts">
	import type { loadRepoIndex } from "#lib/server/repoIndex.ts";

	type IndexData = Awaited<ReturnType<typeof loadRepoIndex>>;
	export type IndexContent = NonNullable<Awaited<IndexData["content"]>>;
	export type IndexLanguages = Awaited<IndexData["languages"]>;
</script>

<script lang="ts">
	import Code from "$icon/code";
	import FolderTree from "$icon/folder-tree";
	import GitBranch from "$icon/git-branch";
	import Logs from "$icon/logs";
	import Tags from "$icon/tags";
	import BranchList from "#lib/components/repo/BranchList.svelte";
	import CommitList from "#lib/components/repo/CommitList.svelte";
	import FileTree from "#lib/components/repo/FileTree.svelte";
	import LanguageList from "#lib/components/repo/LanguageList.svelte";
	import RepoSection from "#lib/components/repo/RepoSection.svelte";
	import TagList from "#lib/components/repo/TagList.svelte";
	import RepoToolbar from "#lib/components/repo/RepoToolbar.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
	import type { GitRepoInfo } from "#lib/components/repo/types.ts";

	interface Props {
		repo: GitRepoInfo;
		content: IndexContent;
		languages: IndexLanguages | Promise<IndexLanguages>;
		bobbinUrl: string;
		pipelineStatuses?: Promise<CommitStatuses | undefined>;
	}

	let { repo, content, languages, bobbinUrl, pipelineStatuses }: Props = $props();

	const base = $derived(`/${repo.ownerHandle}/${repo.name}`);
</script>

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
		<RepoSection
			class="pb-2 md:border-r md:border-border-default"
			title="Files"
			icon={FolderTree}
			headerClass="max-md:hidden"
			bodyClass="-mx-1.5"
			clamp
		>
			<FileTree
				ownerHandle={repo.ownerHandle}
				repoName={repo.name}
				ref={content.ref}
				entries={content.files}
				clamp
			/>
		</RepoSection>

		<div class="hidden flex-col divide-y divide-border-default md:flex">
			{#if content.commits.length > 0}
				<RepoSection
					title="Commits"
					icon={Logs}
					href={`${base}/commits/${encodeURIComponent(content.ref)}`}
					bodyClass="-mx-1.5"
					count={content.totalCommits}
				>
					<CommitList
						ownerHandle={repo.ownerHandle}
						repoName={repo.name}
						commits={content.commits}
						tagsByCommit={content.tagsByCommit}
						{pipelineStatuses}
					/>
				</RepoSection>
			{/if}

			{#if content.branches.length > 0}
				<RepoSection
					title="Branches"
					icon={GitBranch}
					href={`${base}/branches`}
					bodyClass="-mx-1.5"
					count={content.totalBranches}
				>
					<BranchList
						ownerHandle={repo.ownerHandle}
						repoName={repo.name}
						branches={content.branches}
						currentRef={content.ref}
					/>
				</RepoSection>
			{/if}

			{#if content.tags.length > 0}
				<RepoSection
					title="Tags"
					icon={Tags}
					href={`${base}/tags`}
					bodyClass="-mx-1.5"
					count={content.totalTags}
				>
					<TagList
						ownerHandle={repo.ownerHandle}
						repoName={repo.name}
						tags={content.tags}
					/>
				</RepoSection>
			{/if}

			<Pending>
				{@const resolved = await languages}
				{#if resolved.length > 0}
					<RepoSection title="Languages" icon={Code} href={`${base}/languages`}>
						<LanguageList languages={resolved} />
					</RepoSection>
				{/if}
			</Pending>
		</div>
	</div>
</Card>
