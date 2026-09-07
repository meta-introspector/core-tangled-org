<script lang="ts">
	import type { Did } from "@atcute/lexicons/syntax";
	import { resolve } from "$app/paths";
	import { untrack } from "svelte";
	import {
		loadDiff,
		type PullDiff as MirrorDiff,
		type PullDiffDeps,
		type PullDiffSpec
	} from "$lib/api/pullDiff";
	import { browser } from "$app/environment";
	import { formatPatchUrl } from "$lib/api/knotmirror";
	import { getPatchStream } from "$lib/api/patchStream";
	import type { CommitDetail } from "$lib/api/repo";
	import { FULL_HASH_RE } from "$lib/api/repo";
	import CommitHeader from "$lib/components/repo/CommitHeader.svelte";
	import PullDiff from "$lib/components/repo/pulls/PullDiff.svelte";
	import type { DiffStyle } from "$lib/components/repo/pierre";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
	import type { CommitStatuses } from "$lib/api/commitStatuses";

	interface Props {
		ownerHandle: string;
		repoName: string;
		// bobbin's repo did, which is how the mirror names this repo
		repoDid?: Did;
		// the ref the page was loaded with. raw downloads only work for full hashes
		ref: string;
		commit: CommitDetail;
		// hex of the first parent, empty for a root commit
		parent?: string;
		changeId?: string;
		// the commit diff always comes from the mirror. pendingSpec: the payload was
		// too big to buffer through ssr, so the browser fetches it on mount
		mirror: {
			diff?: MirrorDiff;
			error?: string;
			pendingSpec?: PullDiffSpec;
			deps: PullDiffDeps;
		};
		// side-by-side or stacked
		diffStyle?: DiffStyle;
		pipelineStatuses?: Promise<CommitStatuses>;
	}

	let {
		ownerHandle,
		repoName,
		repoDid,
		ref,
		commit,
		parent = "",
		changeId = "",
		mirror,
		diffStyle = "unified",
		pipelineStatuses
	}: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}`);

	let deferred = $state<{ spec?: PullDiffSpec; diff?: MirrorDiff; error?: string }>({});
	$effect(() => {
		const spec = mirror.pendingSpec;
		if (!spec || deferred.spec === spec) return;
		deferred = { spec };
		const deps = untrack(() => mirror.deps);
		loadDiff(deps, spec).then(
			(diff) => {
				if (deferred.spec === spec) deferred = { spec, diff };
			},
			() => {
				if (deferred.spec === spec) {
					deferred = { spec, error: "Could not load commit diff from the mirror" };
				}
			}
		);
	});
	const mirrorDiff = $derived(
		mirror.pendingSpec && deferred.spec === mirror.pendingSpec ? deferred.diff : mirror.diff
	);
	const mirrorError = $derived(
		mirror.pendingSpec && deferred.spec === mirror.pendingSpec ? deferred.error : mirror.error
	);
	const mirrorLoading = $derived(Boolean(mirror.pendingSpec) && !mirrorDiff && !mirrorError);

	// the raw commit route only accepts full sha1/sha256 hex, anything shorter 404s
	const downloadUrls = $derived(
		FULL_HASH_RE.test(ref)
			? {
					patch: resolve(`${base}/commit/${ref}.patch` as "/"),
					diff: resolve(`${base}/commit/${ref}.diff` as "/")
				}
			: undefined
	);
	const patchUrl = $derived(
		repoDid && parent && mirror.deps.git.via === "mirror"
			? formatPatchUrl(mirror.deps.git.ctx.serviceUrl, {
					repo: repoDid,
					from: parent,
					to: ref
				})
			: undefined
	);

	// Lookup rather than effect to avoid transient undefined triggering duplicate fetch.
	const patch = $derived(browser && patchUrl ? getPatchStream(patchUrl) : undefined);
</script>

<div class="flex flex-col gap-4 px-4 pb-4">
	<TabPanel class="rounded-tl-none">
		<CommitHeader {ownerHandle} {repoName} {commit} {parent} {changeId} {pipelineStatuses} />
	</TabPanel>
	<PullDiff
		deps={mirror.deps}
		diff={mirrorDiff}
		error={mirrorError}
		loading={mirrorLoading}
		{diffStyle}
		styleHref={(style) => `?diff=${style}`}
		{downloadUrls}
		{patchUrl}
		{patch}
		hasPageHeader={false}
	/>
</div>
