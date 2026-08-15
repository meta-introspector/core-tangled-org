<script lang="ts">
	import type { Snippet } from "svelte";
	import { routePath } from "$lib/routes";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import User from "$lib/components/ui/User.svelte";
	import PullStatePill, { type PullStatePillVariants } from "./PullStatePill.svelte";

	interface Props {
		state: PullStatePillVariants["state"];
		authorHandle: string;
		authorDid: string;
		// the mock loader does not give this yet, and the separator hides with it
		createdAt?: string;
		ownerHandle: string;
		repoName: string;
		targetBranch: string;
		// a patch-based pull does not have this, because it has no branch to point at
		sourceBranch?: string;
		// set only when the source branch is in a fork, as `owner/repo` or as a did
		sourceRepo?: string;
		actions?: Snippet;
	}

	let {
		state,
		authorHandle,
		authorDid,
		createdAt,
		ownerHandle,
		repoName,
		targetBranch,
		sourceBranch,
		sourceRepo,
		actions
	}: Props = $props();

	const treeHref = (repo: string, ref: string) =>
		routePath(`/${repo}/tree/${encodeURIComponent(ref)}`);
	const target = $derived(`${ownerHandle}/${repoName}`);
	const chip =
		"inline-flex items-center gap-0.5 rounded-sm bg-background-inset px-2 typography-monospace-small";
</script>

<div
	class="flex flex-wrap items-center gap-x-1 gap-y-1.5 typography-paragraph-small text-foreground-muted"
>
	<PullStatePill {state} />

	<span class="ml-1 flex items-center gap-1">
		opened by
		<User size="small" handle={authorHandle} did={authorDid} link />
	</span>

	{#if createdAt}
		<span class="before:mr-1 before:content-['·']">
			<TimeAgo value={createdAt} />
		</span>
	{/if}

	<span class="flex items-center gap-1 before:mr-1 before:content-['·']">
		targeting
		<span class={chip}>
			<a href={treeHref(target, targetBranch)} class="no-underline hover:underline"
				>{targetBranch}</a
			>
		</span>
	</span>

	{#if sourceBranch}
		<span class="flex items-center gap-1">
			from
			<span class={chip}>
				{#if sourceRepo}
					<a href={routePath(`/${sourceRepo}`)} class="no-underline hover:underline"
						>fork</a
					>:
				{/if}
				<a
					href={treeHref(sourceRepo ?? target, sourceBranch)}
					class="no-underline hover:underline">{sourceBranch}</a
				>
			</span>
		</span>
	{/if}

	{#if actions}
		<div class="ml-auto flex items-center gap-2">
			{@render actions()}
		</div>
	{/if}
</div>
