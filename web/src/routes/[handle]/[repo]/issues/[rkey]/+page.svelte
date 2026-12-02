<script lang="ts">
	import { page } from "$app/state";
	import type { PageData } from "./$types";
	import Bones from "#lib/components/ui/Bones.svelte";
	import repoIssuesIssuethreadviewSkeletonFixture from "#lib/bones/repo-issues-issuethreadview--skeleton-fixture.bones.json";
	import IssueThreadView from "#lib/components/repo/issues/IssueThreadView.svelte";
	import EmptyState from "#lib/components/ui/EmptyState.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import PageTitle from "#lib/components/seo/PageTitle.svelte";
	import { issueCard } from "#lib/seo/og.ts";
	import { ifPublic } from "#lib/api/public.ts";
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
</script>

<Pending key={data.repo}>
	{@const repo = await data.repo}
	<Pending key={data.page}>
		{@const result = await data.page}
		{@const issue =
			result.kind === "ok" && result.issue.moderation === undefined ? result.issue : null}
		{@const title = `${issue?.title || "Issue"} · ${repo.name} · Tangled`}
		{#if ifPublic(repo)}
			<Meta
				{title}
				description={(issue && result.kind === "ok" && result.summary) ||
					`Issue${result.kind === "ok" ? ` #${result.issue.rkey}` : ""} in ${repo.name} on Tangled.`}
				canonical={`https://tangled.org/${repo.ownerHandle}/${repo.name}/issues/${page.params.rkey}`}
				type="article"
				image={issue && result.kind === "ok"
					? issueCard(
							repo,
							{ ...issue, commentCount: result.comments.total },
							data.publicConfig?.ogreUrl
						)
					: undefined}
			/>
		{:else}
			<PageTitle {title} />
		{/if}
	</Pending>
</Pending>

<Pending>
	{#snippet skeleton()}
		<Bones capture={repoIssuesIssuethreadviewSkeletonFixture} />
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
