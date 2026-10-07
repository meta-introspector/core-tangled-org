<script lang="ts">
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import GitCommitHorizontal from "$icon/git-commit-horizontal";
	import GitPullRequest from "$icon/git-pull-request";
	import Play from "$icon/play";
	import Layers2 from "$icon/layers-2";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentLabel, segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import ListToolbar from "$lib/components/ui/ListToolbar.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesCount from "$lib/bones/bones-loadingprimitives--count.bones.json";
	import type { PipelineFilter } from "$lib/components/repo/pipelines/pipeline";
	import PipelineSearch from "$lib/components/repo/pipelines/PipelineSearch.svelte";
	import { formatCount, plural } from "$lib/format";

	interface Props {
		ownerHandle: string;
		repoName: string;
		filter: PipelineFilter;
		total: number | Promise<number>;
	}

	let { ownerHandle, repoName, filter, total }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/pipelines`);

	const segmentHref = (kind: PipelineFilter) => {
		const query = page.url.searchParams.get("q");
		const suffix = query ? `&q=${encodeURIComponent(query)}` : "";
		return resolve(`${base}?trigger=${kind}${suffix}` as "/");
	};

	const count =
		"flex items-center gap-xs typography-paragraph-small whitespace-nowrap text-foreground-muted md:mr-2.5 md:ml-xs";
</script>

<ListToolbar>
	{#snippet search()}
		<PipelineSearch {filter} />
	{/snippet}

	{#snippet filters()}
		<ButtonGroup segmented>
			<Button
				href={segmentHref("all")}
				{...segmentProps(filter === "all", true)}
				icon={Layers2}
			>
				<span class={segmentLabel(filter === "all")}>All</span>
			</Button>
			<Button
				href={segmentHref("push")}
				{...segmentProps(filter === "push", true)}
				icon={GitCommitHorizontal}
			>
				<span class={segmentLabel(filter === "push")}>Push</span>
			</Button>
			<Button
				href={segmentHref("pull_request")}
				{...segmentProps(filter === "pull_request", true)}
				icon={GitPullRequest}
			>
				<!-- nbsp: a plain space between the spans gets collapsed away -->
				<span class={segmentLabel(filter === "pull_request")}
					>Pull<span class="hidden sm:inline">&nbsp;request</span></span
				>
			</Button>
		</ButtonGroup>
	{/snippet}

	{#snippet trailing()}
		<Pending>
			{#snippet skeleton()}
				<span class={count}>
					<Play class="size-3.5 shrink-0" aria-hidden="true" />
					<Bones
						capture={bonesLoadingprimitivesCount}
						class="inline-block w-5 align-middle"
					/>
					pipeline runs
				</span>
			{/snippet}
			{@const value = await total}
			{#if value > 0}
				<span class={count}>
					<Play class="size-3.5 shrink-0" aria-hidden="true" />
					{formatCount(value)} pipeline {plural(value, "run", "runs")}
				</span>
			{/if}
		</Pending>
	{/snippet}
</ListToolbar>
