<script lang="ts">
	import { page } from "$app/state";
	import { createBobbinClient } from "$lib/api/client";
	import { knotMirrorTarget } from "$lib/api/gitclient";
	import { formatPatchUrl } from "$lib/api/knotmirror";
	import { liveCommitStatuses } from "$lib/api/liveCommitStatuses.svelte";
	import type { CommitDetail } from "$lib/api/repo";
	import type { RepoInfo } from "$lib/components/repo/types";
	import Bones from "$lib/components/ui/Bones.svelte";
	import repoCommitviewFullCommit from "$lib/bones/repo-commitview--full-commit.bones.json";
	import CommitView from "$lib/components/repo/CommitView.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Meta from "$lib/components/seo/Meta.svelte";
	import type { DiffStyle } from "$lib/components/repo/pierre";

	let { data } = $props();

	const diffStyle = $derived<DiffStyle>(
		page.url.searchParams.get("diff") === "split" ? "split" : "unified"
	);

	const synchronousRepo = $derived(data.repo instanceof Promise ? null : data.repo);
	let asyncRepo = $state<RepoInfo | null>(null);
	let asyncCommitPage = $state<Awaited<typeof data.commitPage> | null>(null);
	let asyncAuthor = $state<Awaited<typeof data.author> | null>(null);

	$effect(() => {
		let active = true;
		void Promise.resolve(data.repo).then((r) => {
			if (active) asyncRepo = r;
		});
		void Promise.resolve(data.commitPage).then((cp) => {
			if (active) asyncCommitPage = cp;
		});
		void Promise.resolve(data.author).then((a) => {
			if (active) asyncAuthor = a;
		});
		return () => {
			active = false;
		};
	});

	const resolvedRepo = $derived(asyncRepo ?? synchronousRepo);
	const repoName = $derived(
		resolvedRepo?.name ?? decodeURIComponent(page.params.repo ?? "")
	);
	const commitSummary = $derived(
		asyncCommitPage?.commit?.subject || `Commit ${data.ref.slice(0, 8)}`
	);
	const commitTitle = $derived(`${commitSummary} · ${repoName} · Tangled`);
	const authorLabel = $derived(
		asyncAuthor?.handle
			? `@${asyncAuthor.handle}`
			: (asyncCommitPage?.commit?.authorName || "Unknown author")
	);
	const commitBodyText = $derived(asyncCommitPage?.commit?.body?.trim());
	const commitDesc = $derived(
		`${commitSummary} by ${authorLabel}${commitBodyText ? ` — ${commitBodyText.replace(/\s+/g, " ").slice(0, 100)}` : ""}`
	);

	const pipelineStatuses = liveCommitStatuses(() =>
		Promise.all([data.repo, data.commitPage]).then(([repo, commitPage]) => ({
			repo,
			shas: commitPage.commit.hash ? [commitPage.commit.hash] : []
		}))
	);
</script>

<Meta title={commitTitle} description={commitDesc} type="article" />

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
		commitPage.diffSpec && commitPage.parent && data.publicConfig.knotMirrorUrl
			? formatPatchUrl(data.publicConfig.knotMirrorUrl, {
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
		{commit}
		parent={commitPage.parent}
		changeId={commitPage.changeId}
		{mirror}
		{diffStyle}
		{pipelineStatuses}
	/>
</Pending>
