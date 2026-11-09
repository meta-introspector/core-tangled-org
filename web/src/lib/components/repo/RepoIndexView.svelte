<script lang="ts">
	import TriangleAlert from "$icon/triangle-alert";
	import RepoIndexPanel from "#lib/components/repo/RepoIndexPanel.svelte";
	import EmptyRepo from "#lib/components/repo/EmptyRepo.svelte";
	import Readme from "#lib/components/repo/Readme.svelte";
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";
	import {
		skeletonIndexContent,
		skeletonRepo
	} from "#lib/components/repo/RepoIndexPanel.samples.ts";
	import Card from "#lib/components/ui/Card.svelte";
	import type { Settled } from "#lib/api/load.ts";
	import { hasGit } from "#lib/api/gitclient.ts";
	import { withImportAvailability } from "#lib/api/repoIndex.ts";
	import type { loadRepoIndex } from "#lib/server/repoIndex.ts";
	import type { ImportState } from "#lib/api/repo.ts";
	import type { CommitStatuses } from "#lib/api/commitStatuses.ts";
	import { NO_ACCESS, type RepoAccess } from "#lib/api/access.ts";
	import type { RepoInfo } from "#lib/components/repo/types.ts";

	interface Props {
		repo: RepoInfo | PromiseLike<RepoInfo>;
		data: Settled<Awaited<ReturnType<typeof loadRepoIndex>>>;
		bobbinUrl: string;
		pipelineStatuses?: Promise<CommitStatuses | undefined>;
		importStatus?: ImportState | null;
		access?: RepoAccess | Promise<RepoAccess>;
	}

	let {
		importStatus = null,
		access = NO_ACCESS,
		pipelineStatuses,
		bobbinUrl,
		data,
		repo
	}: Props = $props();

	const indexed = $derived(joined(repo, data.content));
</script>

<Skeleton
	data={indexed}
	sample={[skeletonRepo, skeletonIndexContent]}
	label="Loading repository"
	errorMessage={rethrow}
>
	{#snippet children([repo, content])}
		{@const availability =
			content && withImportAvailability(content.availability, importStatus)}
		{#if !hasGit(repo) || !content || availability !== "ok"}
			<Card class="relative mx-auto w-full">
				{#if !hasGit(repo) || !content}
					<p
						class="flex h-96 items-center justify-center text-center text-foreground-subtle"
					>
						This repository doesn't support git. You can still create issues.
					</p>
				{:else if availability === "not-synced"}
					<p
						class="flex h-96 items-center justify-center text-center text-foreground-subtle"
					>
						This repository hasn't been mirrored yet. Its content will appear here once
						it syncs.
					</p>
				{:else if availability === "error"}
					<div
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
							This repository is still importing from {repo.importSource ??
								"its source"}. Its content will appear here as it lands.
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
				{:else if availability === "empty"}
					<EmptyRepo {repo} canPush={(await access).canPush} />
				{/if}
			</Card>
		{:else}
			<RepoIndexPanel
				{repo}
				{content}
				languages={data.languages}
				{bobbinUrl}
				{pipelineStatuses}
			/>
		{/if}
	{/snippet}
</Skeleton>

<Skeleton
	data={indexed}
	sample={[skeletonRepo, skeletonIndexContent]}
	label="Loading readme"
	errorMessage={rethrow}
>
	{#snippet children([repo, content])}
		{#if content?.readme}
			<Readme
				filename={content.readme.filename}
				contents={content.readme.contents}
				markup={repoMarkupContext(`${repo.ownerHandle}/${repo.name}`, content.ref)}
			/>
		{/if}
	{/snippet}
</Skeleton>
