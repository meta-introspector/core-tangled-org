<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const pipelineToolbar = tv({
		slots: {
			// same grid as IssueToolbar
			root: "grid grid-cols-[auto_1fr_auto] gap-2",
			search: "col-span-3 sm:col-span-1 sm:col-start-2",
			group: "sm:row-start-1",
			count: "col-start-3 row-start-2 flex items-center gap-2 self-center justify-self-end typography-paragraph-small whitespace-nowrap text-foreground-muted sm:row-start-1 md:mr-2.5 md:ml-2",
			qualifier: "hidden sm:inline"
		}
	});
</script>

<script lang="ts">
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import Play from "$icon/play";
	import Layers2 from "$icon/layers-2";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import uiLoadingprimitivesCount from "$lib/bones/ui-loadingprimitives--count.bones.json";
	import type { PipelineFilter } from "./pipeline";
	import PipelineSearch from "./PipelineSearch.svelte";
	import { formatCount } from "$lib/format";

	interface Props {
		ownerHandle: string;
		repoName: string;
		filter: PipelineFilter;
		/** how many runs match the tab and query */
		total: number | Promise<number>;
	}

	let { ownerHandle, repoName, filter, total }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/pipelines`);

	// keep the query when switching tabs
	const segmentHref = (kind: PipelineFilter) => {
		const query = page.url.searchParams.get("q");
		const suffix = query ? `&q=${encodeURIComponent(query)}` : "";
		return resolve(`${base}?trigger=${kind}${suffix}` as "/");
	};

	const classes = pipelineToolbar();
</script>

<div class={classes.root()}>
	<div class={classes.search()}>
		<PipelineSearch {filter} />
	</div>

	<ButtonGroup class={classes.group()}>
		<!-- no manual segment: the appview only filters push and pull request -->
		<Button
			size="small"
			href={segmentHref("all")}
			{...segmentProps(filter === "all")}
			icon={Layers2}
		>
			All
		</Button>
		<Button
			size="small"
			href={segmentHref("push")}
			{...segmentProps(filter === "push")}
			icon={GitCommitHorizontal}
		>
			Push
		</Button>
		<Button
			size="small"
			href={segmentHref("pull_request")}
			{...segmentProps(filter === "pull_request")}
			icon={GitPullRequest}
		>
			<!-- nbsp: a plain space between the spans gets collapsed away -->
			<span>Pull<span class={classes.qualifier()}>&nbsp;request</span></span>
		</Button>
	</ButtonGroup>

	{@render pendingCount(total)}
</div>

{#snippet pendingCount(value: number | Promise<number>)}
	<Pending>
		{#snippet skeleton()}
			<span class={classes.count()}>
				<Play />
				<Bones capture={uiLoadingprimitivesCount} class="inline-block w-5 align-middle" />
				pipeline runs
			</span>
		{/snippet}
		{@const count = await value}
		{#if count > 0}
			<span class={classes.count()}>
				<Play />
				{formatCount(count)} pipeline {count === 1 ? "run" : "runs"}
			</span>
		{/if}
	</Pending>
{/snippet}
