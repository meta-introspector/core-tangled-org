<script lang="ts">
	import { page } from "$app/state";
	import type { PageData } from "./$types";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import type { IssueThreadResult } from "./+page.server";
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import {
		issue as sampleIssue,
		issueMarkup,
		issueRepo,
		issueComments
	} from "#lib/components/repo/issues/IssueThreadView.samples.ts";
	import IssueThreadView from "#lib/components/repo/issues/IssueThreadView.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import { rethrow } from "#lib/components/ui/rethrow.svelte";
	import { joined } from "#lib/joined.ts";
	import { NO_SUBJECT_LABELS } from "#lib/api/labels.ts";
	import { NO_ACCESS } from "#lib/api/access.ts";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { issueCard } from "#lib/seo/og.ts";
	import { trackVisit } from "#lib/components/timeline/recents.svelte.ts";

	let { data }: { data: PageData } = $props();

	const thread = $derived(joined(data.repo, data.page, data.labels, data.viewerAccess));
	const sampleResult: IssueThreadResult = {
		kind: "ok",
		issue: sampleIssue,
		summary: sampleIssue.body,
		comments: issueComments,
		markup: issueMarkup
	};

	trackVisit(async () => {
		const [repo, result] = await Promise.all([data.repo, data.page]);
		if (result.kind !== "ok") return null;
		const { issue } = result;
		return {
			kind: "issue",
			ownerHandle: repo.ownerHandle,
			repoName: repo.name,
			title: issue.moderation === undefined ? issue.title : "Issue",
			rkey: issue.rkey,
			open: issue.state === "open"
		};
	});

	const synchronousRepo = $derived(data.repo instanceof Promise ? null : data.repo);
	let asyncRepo = $state<RepoInfo | null>(null);
	let asyncPageResult = $state<IssueThreadResult | null>(null);

	$effect(() => {
		let active = true;
		void Promise.resolve(data.repo).then((r) => {
			if (active) asyncRepo = r;
		});
		void Promise.resolve(data.page).then((res) => {
			if (active) asyncPageResult = res;
		});
		return () => {
			active = false;
		};
	});

	const resolvedRepo = $derived(asyncRepo ?? synchronousRepo);
	const repoName = $derived(resolvedRepo?.name ?? decodeURIComponent(page.params.repo ?? ""));
	const currentResult = $derived(
		asyncPageResult ?? (data.page instanceof Promise ? null : data.page)
	);
	const issueData = $derived(currentResult?.kind === "ok" ? currentResult.issue : null);
	const labeled = $derived(issueData?.moderation !== undefined);
	const issueTitle = $derived((!labeled && issueData?.title) || "Issue");
	const pageTitle = $derived(`${issueTitle} · ${repoName} · Tangled`);
	const repoOwner = $derived(
		resolvedRepo?.ownerHandle ?? decodeURIComponent(page.params.handle ?? "")
	);
	const canonicalUrl = $derived(
		`https://tangled.org/${repoOwner}/${repoName}/issues/${page.params.rkey}`
	);
	const issueDesc = $derived(
		(!labeled && currentResult?.kind === "ok" && currentResult.summary) ||
			`Issue${issueData?.rkey ? ` #${issueData.rkey}` : ""} in ${repoName} on Tangled.`
	);
</script>

<Meta
	title={pageTitle}
	description={issueDesc}
	canonical={canonicalUrl}
	type="article"
	image={issueData && resolvedRepo && !labeled
		? issueCard(
				resolvedRepo,
				{
					...issueData,
					commentCount: currentResult?.kind === "ok" ? currentResult.comments.total : 0
				},
				page.data.publicConfig?.ogreUrl
			)
		: undefined}
/>

<Skeleton
	data={thread}
	sample={[issueRepo, sampleResult, NO_SUBJECT_LABELS, NO_ACCESS]}
	label="Loading issue"
	errorMessage={rethrow}
>
	{#snippet children([repo, result, labels, access])}
		{#if result.kind === "ok"}
			<IssueThreadView
				issue={result.issue}
				comments={result.comments}
				markup={result.markup}
				{repo}
				bobbinUrl={data.publicConfig?.bobbinUrl}
				{labels}
				canPush={access.canPush}
			/>
		{:else if result.kind === "not-found"}
			<EmptyState message="Issue not found." />
		{:else if result.kind === "error"}
			<ErrorAlert label={result.message} />
		{/if}
	{/snippet}
</Skeleton>
