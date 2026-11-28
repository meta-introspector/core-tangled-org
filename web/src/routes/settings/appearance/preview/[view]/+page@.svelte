<script lang="ts">
	import { page } from "$app/state";
	import Button from "#lib/components/ui/Button.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import ProfileChrome from "#lib/components/profile/ProfileChrome.svelte";
	import OverviewTab from "#lib/components/profile/tabs/OverviewTab.svelte";
	import PullApproveCi from "#lib/components/repo/pulls/PullApproveCi.svelte";
	import IssueThreadView from "#lib/components/repo/issues/IssueThreadView.svelte";
	import RepoFrame from "#lib/components/repo/RepoFrame.svelte";
	import RepoIndexView from "#lib/components/repo/RepoIndexView.svelte";
	import TimelineView from "#lib/components/timeline/TimelineView.svelte";
	import { renderComboboxOptions } from "#lib/components/ui/Combobox.svelte";
	import PullViewPage from "#routes/[handle]/[repo]/pulls/[rkey]/[version]/[[range]]/PullViewPage.svelte";
	import {
		ciStatuses,
		issueData,
		pullData,
		pullDiff
	} from "#routes/settings/appearance/samples/discussion.ts";
	import {
		frame,
		index,
		overview,
		profile,
		repo,
		timeline
	} from "#routes/settings/appearance/samples/repo.ts";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();
	const view = $derived(data.view);
	renderComboboxOptions();
</script>

<svelte:head><meta name="robots" content="noindex" /></svelte:head>
<div data-preview-page={view} data-preview-external={data.allowExternal}>
	{#if view === "dashboard"}
		<TimelineView {...timeline()} />
	{:else if view === "profile"}
		<section class="mx-auto w-full max-w-page py-xl max-sm:px-0.5">
			<ProfileChrome {...profile}>
				{#snippet content()}<OverviewTab {...overview} />{/snippet}
			</ProfileChrome>
		</section>
	{:else}
		<RepoFrame
			{...frame}
			activeTab={view === "issue" ? "issues" : view === "pull" ? "pulls" : "overview"}
			bare={view === "pull"}
			fullWidth={view === "pull"}
		>
			{#if view === "repository"}
				<RepoIndexView {repo} data={index} bobbinUrl="https://bobbin.invalid" />
				<Modal
					eager
					id="greeting-example"
					title="Greeting preview"
					description="Hello, Fern!"
				>
					{#snippet footer()}
						<Button variant="primary" command="close" commandfor="greeting-example"
							>Close</Button
						>
					{/snippet}
				</Modal>
			{:else if view === "issue"}
				<IssueThreadView {...issueData(page.url.origin)} />
			{:else}
				<PullViewPage
					data={pullData(page.url.origin)}
					ssrDiff={await pullDiff()}
					ssrStatuses={ciStatuses}
				>
					{#snippet extraActions()}<PullApproveCi changedWorkflows={[]} />{/snippet}
				</PullViewPage>
			{/if}
		</RepoFrame>
	{/if}
</div>

<style>
	/* sample users have no avatar. show the gradient instead of a broken image */
	[data-preview-page] :global(img[src^="/avatar/"]) {
		visibility: hidden;
	}
</style>
