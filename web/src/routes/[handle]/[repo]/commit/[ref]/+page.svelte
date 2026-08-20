<script lang="ts">
	import { page } from "$app/state";
	import { commitStatuses } from "$lib/api/commitStatuses";
	import { toCommitDetail } from "$lib/api/repo";
	import CommitView from "$lib/components/repo/CommitView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import type { DiffStyle } from "$lib/components/repo/pierre";

	let { data } = $props();

	const diffStyle = $derived<DiffStyle>(
		page.url.searchParams.get("diff") === "split" ? "split" : "unified"
	);
</script>

<Pending>
	{@const repo = await data.repo}
	{@const commitDiff = await data.commitDiff}
	{@const wire = commitDiff.commit ?? {}}
	{@const commit = toCommitDetail(wire)}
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
		pipelineStatuses={commitStatuses(
			repo.spindle,
			repo.ownerHandle,
			repo.name,
			commit.hash ? [commit.hash] : []
		)}
	/>
</Pending>
