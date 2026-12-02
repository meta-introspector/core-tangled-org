<script lang="ts">
	import { createBobbinClient } from "#lib/api/client.ts";
	import { knotMirrorTarget } from "#lib/api/gitclient.ts";
	import { formatPatchUrl } from "#lib/api/knotmirror.ts";
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import type { CommitDetail } from "#lib/api/repo.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import repoCommitviewFullCommit from "#lib/bones/repo-commitview--full-commit.bones.json";
	import CommitView from "#lib/components/repo/CommitView.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import PageTitle from "#lib/components/seo/PageTitle.svelte";
	import { ifPublic } from "#lib/api/public.ts";
	import { commitCard } from "#lib/seo/og.ts";
	import { urlDiffStyle } from "#lib/components/repo/diffStyle.svelte.ts";

	let { data } = $props();

	const diffStyle = $derived(urlDiffStyle());

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.repo, data.commitPage]).then(([repo, commitPage]) => ({
			repo,
			shas: commitPage.commit.hash ? [commitPage.commit.hash] : []
		}))
	);
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoCommitviewFullCommit} />
	{/snippet}
	{@const repo = await data.repo}
	{@const commitPage = await data.commitPage}
	{@const author = await data.author}
	{@const commit = {
		...commitPage.commit,
		authorDid: author?.did,
		authorHandle: author?.handle
	} satisfies CommitDetail}
	{@const patchPreload =
		commitPage.diffSpec && commitPage.parents[0]
			? formatPatchUrl(data.publicConfig.bobbinUrl, {
					repo: commitPage.repoDid,
					from: commitPage.parents[0],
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
	{#if ifPublic(repo)}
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
	{:else}
		<PageTitle title={data.meta.title} />
	{/if}
	{#if patchPreload}
		<!-- In body because svelte:head cannot be placed inside conditional blocks. -->
		<!-- a preload only serves a fetch with the same credentials. the server can't see bobbin's
		     half and guesses from the web's, so a refused bobbin half costs a second download -->
		<link
			rel="preload"
			href={patchPreload}
			as="fetch"
			crossorigin={data.viewer && data.viewer.did === data.auth?.did
				? "use-credentials"
				: "anonymous"}
			fetchpriority="high"
		/>
	{/if}
	<CommitView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		repoDid={commitPage.repoDid}
		ref={data.ref}
		{commit}
		parents={commitPage.parents}
		changeId={commitPage.changeId}
		{mirror}
		{diffStyle}
		{pipelineStatuses}
		refNames={data.refNames}
	/>
</Pending>
