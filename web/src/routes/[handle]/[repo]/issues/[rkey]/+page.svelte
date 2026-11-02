<script lang="ts">
	import { page } from "$app/state";
	import type { PageData } from "./$types";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import type { IssueThreadResult } from "./+page.server";
	import { Skeleton } from "skullet/svelte";
	import {
		issue as sampleIssue,
		issueMarkup,
		issueRepo,
		issueThreads
	} from "#lib/components/repo/issues/IssueThreadView.samples.ts";
	import IssueThreadView from "#lib/components/repo/issues/IssueThreadView.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { issueCard } from "#lib/seo/og.ts";
	import { trackVisit } from "#lib/components/timeline/recents.svelte.ts";

	let { data }: { data: PageData } = $props();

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
		!labeled && issueData?.body?.trim()
			? issueData.body.trim().slice(0, 160).replace(/\s+/g, " ")
			: `Issue${issueData?.rkey ? ` #${issueData.rkey}` : ""} in ${repoName} on Tangled.`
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
					commentCount: currentResult?.kind === "ok" ? currentResult.comments.length : 0
				},
				page.data.publicConfig?.ogreUrl
			)
		: undefined}
/>

<Pending>
	{#snippet skeleton()}
		<Skeleton loading>
			<IssueThreadView
				issue={sampleIssue}
				comments={issueThreads}
				markup={issueMarkup}
				repo={issueRepo}
			/>
		</Skeleton>
	{/snippet}
	{@const repo = await data.repo}
	{@const result = await data.page}
	{@const labels = await data.labels}
	{@const access = await data.viewerAccess}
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
</Pending>
