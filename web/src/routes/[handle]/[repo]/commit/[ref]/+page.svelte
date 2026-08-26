<script lang="ts">
	import { page } from "$app/state";
	import { liveCommitStatuses } from "$lib/api/liveCommitStatuses.svelte";
	import { toCommitDetail, type CommitDetail } from "$lib/api/repo";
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
		Promise.all([data.repo, data.commitDiff]).then(([repo, commitDiff]) => {
			const commit = toCommitDetail(commitDiff.commit ?? {});
			return { repo, shas: commit.hash ? [commit.hash] : [] };
		})
	);
</script>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoCommitviewFullCommit} />
	{/snippet}
	{@const repo = await data.repo}
	{@const commitDiff = await data.commitDiff}
	{@const wire = commitDiff.commit ?? {}}
	{@const author = await data.author}
	{@const commit = {
		...toCommitDetail(wire),
		authorDid: author?.did,
		authorHandle: author?.handle
	} satisfies CommitDetail}
	<CommitView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		ref={data.ref}
		{commit}
		parent={wire.parent ?? ""}
		changeId={wire.change_id ?? ""}
		files={commitDiff.diff ?? []}
		stat={commitDiff.stat}
		{diffStyle}
		prerendered={await data.prerendered}
		{pipelineStatuses}
	/>
</Pending>
