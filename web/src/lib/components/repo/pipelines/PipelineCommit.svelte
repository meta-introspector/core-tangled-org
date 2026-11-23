<script lang="ts">
	import { resolve } from "$app/paths";
	import GitPullRequest from "$icon/git-pull-request";
	import type { PipelineSummary } from "#lib/components/repo/types.ts";
	import Button from "#lib/components/ui/Button.svelte";

	interface Props {
		ownerHandle: string;
		repoName: string;
		pipeline: PipelineSummary;
	}

	let { ownerHandle, repoName, pipeline }: Props = $props();

	const commitHref = $derived(
		resolve(`/${ownerHandle}/${repoName}/commit/${pipeline.sha}` as "/")
	);
</script>

{#if pipeline.sha}
	<a
		href={commitHref}
		class="shrink-0 rounded-md bg-background-inset px-xs py-3xs typography-monospace-small text-foreground-default no-underline hover:underline"
	>
		{pipeline.sha.slice(0, 8)}
	</a>
{/if}
{#if pipeline.trigger.kind === "pull_request" && pipeline.trigger.pullPath}
	<Button
		href={resolve(pipeline.trigger.pullPath as "/")}
		icon={GitPullRequest}
		size="small"
		variant="ghost">Open PR</Button
	>
{/if}
