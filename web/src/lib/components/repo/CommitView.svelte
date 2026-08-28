<script lang="ts">
	import type { ResourceUri } from "@atcute/lexicons";
	import type { Did } from "@atcute/lexicons/syntax";
	import { resolve } from "$app/paths";
	import type { DiffFile, DiffStat } from "$lib/api/diff";
	import type { PullDiff as MirrorDiff, PullDiffDeps } from "$lib/api/pullDiff";
	import type { CommitDetail } from "$lib/api/repo";
	import { FULL_HASH_RE } from "$lib/api/repo";
	import CommitHeader from "$lib/components/repo/CommitHeader.svelte";
	import DiffView from "$lib/components/repo/DiffView.svelte";
	import PullDiff from "$lib/components/repo/pulls/PullDiff.svelte";
	import type { DiffStyle } from "$lib/components/repo/pierre";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import type { CommitStatuses } from "$lib/api/commitStatuses";

	interface Props {
		ownerHandle: string;
		repoName: string;
		repoUri: ResourceUri;
		// bobbin's repo did, which is how the mirror names this repo
		repoDid?: Did;
		bobbinUrl: string;
		// the ref the page was loaded with. raw downloads only work for full hashes
		ref: string;
		commit: CommitDetail;
		// hex of the first parent, empty for a root commit
		parent?: string;
		changeId?: string;
		files: DiffFile[];
		stat?: DiffStat;
		mirror?: { diff?: MirrorDiff; error?: string; deps: PullDiffDeps };
		// side-by-side or stacked
		diffStyle?: DiffStyle;
		// server-prerendered shadow dom per row key, only for the initial ssr
		prerendered?: Record<string, string>;
		pipelineStatuses?: Promise<CommitStatuses>;
	}

	let {
		ownerHandle,
		repoName,
		repoUri,
		repoDid,
		bobbinUrl,
		ref,
		commit,
		parent = "",
		changeId = "",
		files,
		stat,
		mirror,
		diffStyle = "unified",
		prerendered,
		pipelineStatuses
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);

	// the raw commit route only accepts full sha1/sha256 hex, anything shorter 404s
	const downloadUrls = $derived(
		FULL_HASH_RE.test(ref)
			? {
					patch: resolve(`${base}/commit/${ref}.patch` as "/"),
					diff: resolve(`${base}/commit/${ref}.diff` as "/")
				}
			: undefined
	);
	const blobBase = $derived(resolve(`${base}/blob/${encodeURIComponent(ref)}` as "/"));
</script>

<div class="flex flex-col gap-4 px-4">
	<TabPanel class="rounded-tl-none">
		<CommitHeader {ownerHandle} {repoName} {commit} {parent} {changeId} {pipelineStatuses} />
	</TabPanel>
	{#if mirror}
		<PullDiff
			deps={mirror.deps}
			diff={mirror.diff}
			error={mirror.error}
			initialDiffStyle={diffStyle}
			{downloadUrls}
			stickyTop="viewport"
		/>
	{:else}
		<DiffView
			{files}
			{stat}
			{diffStyle}
			{downloadUrls}
			{blobBase}
			{prerendered}
			blameSource={parent ? { bobbinUrl, repo: repoUri, repoDid, ref: parent } : undefined}
		/>
	{/if}
</div>
