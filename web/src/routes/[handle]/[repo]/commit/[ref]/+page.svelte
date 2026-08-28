<script lang="ts">
	import type { ResourceUri } from "@atcute/lexicons";
	import { page } from "$app/state";
	import { createBobbinClient } from "$lib/api/client";
	import { knotMirrorTarget } from "$lib/api/gitclient";
	import { liveCommitStatuses } from "$lib/api/liveCommitStatuses.svelte";
	import type { CommitDetail } from "$lib/api/repo";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoCommitviewFullCommit from "$lib/bones/repo-commitview--full-commit.bones.json";
	import CommitView from "$lib/components/repo/CommitView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import type { DiffStyle } from "$lib/components/repo/pierre";

	let { data } = $props();

	const diffStyle = $derived<DiffStyle>(
		page.url.searchParams.get("diff") === "split" ? "split" : "unified"
	);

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
	{@const mirror = {
		diff: commitPage.diff,
		error: commitPage.diffError,
		deps: {
			ctx: createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl }),
			git: knotMirrorTarget(
				data.publicConfig,
				{ repoDid: commitPage.repoDid },
				globalThis.fetch
			)
		}
	}}
	<CommitView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		repoUri={repo.uri as ResourceUri}
		repoDid={commitPage.repoDid}
		bobbinUrl={data.publicConfig.bobbinUrl}
		ref={data.ref}
		{commit}
		parent={commitPage.parent}
		changeId={commitPage.changeId}
		files={[]}
		{mirror}
		{diffStyle}
		{pipelineStatuses}
	/>
</Pending>
