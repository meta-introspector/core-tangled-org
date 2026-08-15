<script lang="ts">
	import { routePath } from "$lib/routes";
	import type { DiffFile, DiffStat } from "$lib/api/diff";
	import type { CommitDetail } from "$lib/api/repo";
	import { FULL_HASH_RE } from "$lib/api/repo";
	import CommitHeader from "./CommitHeader.svelte";
	import DiffView from "./DiffView.svelte";
	import type { DiffStyle } from "./pierre";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import type { CommitStatuses } from "$lib/api/commitStatuses";

	interface Props {
		ownerHandle: string;
		repoName: string;
		// the ref used to load the page. raw downloads work only for full hashes
		ref: string;
		commit: CommitDetail;
		// the hex of the first parent. this is empty for a root commit
		parent?: string;
		changeId?: string;
		files: DiffFile[];
		stat?: DiffStat;
		// this diff shows as side-by-side or stacked
		diffStyle?: DiffStyle;
		// the server-prerendered shadow dom, keyed per row. it exists only for the initial ssr
		prerendered?: Record<string, string>;
		pipelineStatuses?: Promise<CommitStatuses>;
	}

	let {
		ownerHandle,
		repoName,
		ref,
		commit,
		parent = "",
		changeId = "",
		files,
		stat,
		diffStyle = "unified",
		prerendered,
		pipelineStatuses
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);

	// the raw commit route accepts full sha1 or sha256 hex only. a shorter ref gets a 404
	const downloadUrls = $derived(
		FULL_HASH_RE.test(ref)
			? {
					patch: routePath(`${base}/commit/${ref}.patch`),
					diff: routePath(`${base}/commit/${ref}.diff`)
				}
			: undefined
	);
	const blobBase = $derived(routePath(`${base}/blob/${encodeURIComponent(ref)}`));
</script>

<div class="flex flex-col gap-4">
	<TabPanel>
		<CommitHeader {ownerHandle} {repoName} {commit} {parent} {changeId} {pipelineStatuses} />
	</TabPanel>
	<DiffView {files} {stat} {diffStyle} {downloadUrls} {blobBase} {prerendered} />
</div>
