<script lang="ts">
	import type { Snippet } from "svelte";
	import Avatar from "$lib/components/ui/Avatar.svelte";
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
		class={`text-foreground-muted italic ${variant === "top" ? "border-b border-border-default bg-background-default py-4 pr-4 pl-6" : "py-4 pr-4"}`}
	>
		This comment was deleted.
	</div>
{:else}
	<div
		class={`flex gap-2 ${variant === "top" ? "border-b border-border-default bg-background-default py-4 pr-4 pl-6" : "py-4 pr-4"}`}
	>
		<div class="flex min-h-8 shrink-0 items-center self-start">
			<ProfilePopover did={authorDid}>
				<Avatar did={authorDid} handle={authorHandle} size="large" />
			</ProfilePopover>
		</div>
		<div class="min-w-0 flex-1">
			<div
				class="flex min-h-8 flex-wrap items-center gap-1 typography-paragraph-small text-foreground-muted"
			>
				<User
					handle={authorHandle}
					did={authorDid}
					size="regular"
					showImage={false}
					handleClass="text-foreground-default"
				/>
				<Separator variant="dot" />
				<TimeAgo value={createdAt} />
				{#if actions}
					<div class="ml-auto shrink-0">{@render actions()}</div>
				{/if}
			</div>
			{#if editor}
				<div class="mt-1">{@render editor()}</div>
			{:else if bodyHtml}
				<article class="markup mt-1" use:enhanceCodeblocks={bodyHtml}>
					<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitised in $lib/markup -->
					{@html bodyHtml}
				</article>
			{:else if body}
				<article class="mt-1 whitespace-pre-wrap text-foreground-default">{body}</article>
			{/if}
			{#if !editor}
				<Reactions {reactions} {subjectUri} onchange={onreactionschange} class="mt-2" />
			{/if}
		</div>
	</div>
{/if}
