<script lang="ts">
	import type { Snippet } from "svelte";
	import VouchAvatar from "$lib/components/profile/VouchAvatar.svelte";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import User from "$lib/components/ui/User.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import Reactions from "$lib/components/reaction/Reactions.svelte";
	import { enhanceCodeblocks } from "$lib/markup/highlight";
	import type { ReactionGroup } from "$lib/components/reaction/reactions";

	interface Props {
		authorHandle: string;
		authorDid: string;
		createdAt: string;
		body: string;
		bodyHtml: string | null;
		variant?: "top" | "reply";
		deleted?: boolean;
		reactions?: ReactionGroup[];
		subjectUri: string;
		onreactionschange?: (next: ReactionGroup[]) => void;
		editor?: Snippet;
		actions?: Snippet;
	}

	let {
		authorHandle,
		authorDid,
		createdAt,
		body,
		bodyHtml,
		variant = "top",
		deleted = false,
		reactions = [],
		subjectUri,
		onreactionschange,
		editor,
		actions
	}: Props = $props();
</script>

{#if deleted}
	<div
		class={`text-foreground-muted italic ${variant === "top" ? "border-b border-border-default bg-background-default p-md pb-lg" : "pt-sm pr-md pb-md"}`}
	>
		This comment was deleted.
	</div>
{:else}
	<div
		class={`grid grid-cols-[auto_minmax(0,1fr)] gap-x-1.5 ${variant === "top" ? "border-b border-border-default bg-background-default p-md pb-lg" : "pt-sm pr-md pb-md"}`}
	>
		<div class="self-center">
			<ProfilePopover identifier={authorDid}>
				<VouchAvatar did={authorDid} handle={authorHandle} size="large" />
			</ProfilePopover>
		</div>
		<div class="flex flex-wrap items-center gap-xs text-foreground-muted">
			<ProfilePopover identifier={authorDid}>
				<User handle={authorHandle} did={authorDid} showImage={false} link />
			</ProfilePopover>
			<Separator variant="dot" />
			<TimeAgo value={createdAt} />
			{#if actions}
				<div class="ml-auto shrink-0">{@render actions()}</div>
			{/if}
		</div>
		<div class="col-start-2">
			{#if editor}
				<div class="mt-2xs">{@render editor()}</div>
			{:else if bodyHtml}
				<article class="markup mt-2xs" use:enhanceCodeblocks={bodyHtml}>
					<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitised in $lib/markup -->
					{@html bodyHtml}
				</article>
			{:else if body}
				<article class="mt-2xs whitespace-pre-wrap text-foreground-default">{body}</article>
			{/if}
			{#if !editor}
				<Reactions {reactions} {subjectUri} onchange={onreactionschange} class="mt-xs" />
			{/if}
		</div>
	</div>
{/if}
