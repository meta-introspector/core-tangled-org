<script lang="ts">
	import { page } from "$app/state";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { knotMirrorTarget } from "#lib/api/gitclient.ts";
	import { formatPatchUrl } from "#lib/api/knotmirror.ts";
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import type { CommitDetail } from "#lib/api/repo.ts";
	import { Skeleton } from "skullet/svelte";
	import { chromeRepo } from "#lib/components/repo/RepoChrome.samples.ts";
	import {
		sampleAuthor,
		sampleCommitPage
	} from "#routes/[handle]/[repo]/commit/[ref]/CommitPage.samples.ts";
	import CommitView from "#lib/components/repo/CommitView.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import { joined } from "#lib/joined.ts";
	import { commitCard } from "#lib/seo/og.ts";
	import type { DiffStyle } from "#lib/components/repo/pierre.ts";

	let { data } = $props();

	const diffStyle = $derived<DiffStyle>(
		page.url.searchParams.get("diff") === "split" ? "split" : "unified"
	);

	const loaded = $derived(joined(data.repo, data.commitPage, data.author));

	const authored = (
		commitPage: typeof sampleCommitPage,
		author: typeof sampleAuthor
	): CommitDetail => ({
		...commitPage.commit,
		authorDid: author?.did,
		authorHandle: author?.handle
	});

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.repo, data.commitPage]).then(([repo, commitPage]) => ({
			repo,
			shas: commitPage.commit.hash ? [commitPage.commit.hash] : []
		}))
	);
</script>

<Pending>
	{@const [repo, commitPage, author] = await loaded}
	{@const commit = authored(commitPage, author)}
	<Meta
		title={data.meta.title}
		description={commit.subject || data.meta.description}
		type={data.meta.type}
		image={commitCard(
			repo,
			{ ...commit, author },
			commitPage.diff?.stat,
			data.publicConfig.ogreUrl
		)}
	/>
</Pending>

<Skeleton
	data={loaded}
	sample={[chromeRepo, sampleCommitPage, sampleAuthor]}
	label="Loading commit"
	errorMessage={rethrow}
>
	{#snippet children([repo, commitPage, author])}
		{@const patchPreload =
			commitPage.diffSpec && commitPage.parent
				? formatPatchUrl(data.publicConfig.bobbinUrl, {
						repo: commitPage.repoDid,
						from: commitPage.parent,
						to: data.ref
					})
				: undefined}
		{@const mirror = {
			diff: commitPage.diff,
			error: commitPage.diffError,
			pendingSpec: commitPage.diffSpec,
			deps: {
				ctx: createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl }),
				git: knotMirrorTarget(
					data.publicConfig,
					{ repoDid: commitPage.repoDid },
					globalThis.fetch
				)
			}
		}}
		{#if patchPreload}
			<!-- In body because svelte:head cannot be placed inside conditional blocks. -->
			<link
				rel="preload"
				href={patchPreload}
				as="fetch"
				crossorigin="anonymous"
				fetchpriority="high"
			/>
		{/if}
		<CommitView
			ownerHandle={repo.ownerHandle}
			repoName={repo.name}
			repoDid={commitPage.repoDid}
			ref={data.ref}
			commit={authored(commitPage, author)}
			parent={commitPage.parent}
			changeId={commitPage.changeId}
			{mirror}
			{diffStyle}
			{pipelineStatuses}
			refNames={data.refNames}
		/>
	{/snippet}
</Skeleton>
