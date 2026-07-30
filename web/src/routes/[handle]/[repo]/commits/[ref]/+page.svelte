<script lang="ts">
	import CommitLogView from "$lib/components/repo/CommitLogView.svelte";

	let { data } = $props();
</script>

<CommitLogView
	ownerHandle={data.repo.ownerHandle}
	repoName={data.repo.name}
	ref={data.ref}
	commits={data.commits}
	tagsByCommit={data.tagsByCommit}
	page={data.page}
	pageCount={data.pageCount}
/>
