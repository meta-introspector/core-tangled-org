<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const comment = tv({
		slots: {
			root: "grid grid-cols-[auto_minmax(0,1fr)] gap-x-1.5",
			avatar: "self-center",
			meta: "flex flex-wrap items-center gap-xs text-foreground-muted",
			actions: "ml-auto shrink-0",
			content: "col-start-2",
			editor: "mt-2xs",
			markup: "markup mt-2xs",
			plain: "mt-2xs whitespace-pre-wrap text-foreground-default",
			reactions: "mt-xs"
		},
		variants: {
			variant: {
				top: { root: "border-b border-border-default bg-background-default p-sm pb-lg" },
				reply: { root: "pt-sm pr-md pb-md" }
			},
			deleted: {
				true: { root: "block text-foreground-muted italic" }
			}
		},
		defaultVariants: {
			variant: "top"
		}
	});

	export type CommentVariants = VariantProps<typeof comment>;
</script>

<script lang="ts">
	import type { Snippet } from "svelte";
	import type { KnotOrigin } from "$lib/api/syntax";
	import VouchAvatar from "$lib/components/profile/VouchAvatar.svelte";
	import ProfilePopover from "$lib/components/profile/ProfilePopover.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import User from "$lib/components/ui/User.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import Reactions from "$lib/components/reaction/Reactions.svelte";
	import { enhanceCodeblocks } from "$lib/markup/highlight";
	import { codeblockToolbars } from "$lib/components/ui/codeblockToolbars";
	import type { ReactionGroup } from "$lib/components/reaction/reactions";

	interface Props {
		authorHandle: string;
		authorDid: string;
		createdAt: string;
		body: string;
		bodyHtml: string | null;
		variant?: CommentVariants["variant"];
		deleted?: boolean;
		reactions?: ReactionGroup[];
		subjectUri: string;
		subjectCid?: string;
		knot?: KnotOrigin;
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
		subjectCid,
		knot,
		onreactionschange,
		editor,
		actions
	}: Props = $props();

	const classes = $derived(comment({ variant, deleted }));
</script>

{#if deleted}
	<div data-testid="deletedCommentNotice" class={classes.root()}>This comment was deleted.</div>
{:else}
	<div class={classes.root()}>
		<div class={classes.avatar()}>
			<ProfilePopover identifier={authorDid}>
				<VouchAvatar did={authorDid} handle={authorHandle} size="large" />
			</ProfilePopover>
		</div>
		<div class={classes.meta()}>
			<ProfilePopover identifier={authorDid}>
				<User handle={authorHandle} did={authorDid} showImage={false} link />
			</ProfilePopover>
			<Separator variant="dot" />
			<TimeAgo value={createdAt} />
			{#if actions}
				<div class={classes.actions()}>{@render actions()}</div>
			{/if}
		</div>
		<div class={classes.content()}>
			{#if editor}
				<div class={classes.editor()}>{@render editor()}</div>
			{:else if bodyHtml}
				<article
					data-testid="commentBody"
					class={classes.markup()}
					use:enhanceCodeblocks={bodyHtml}
					use:codeblockToolbars={bodyHtml}
				>
					<!-- eslint-disable-next-line svelte/no-at-html-tags -- sanitised in $lib/markup -->
					{@html bodyHtml}
				</article>
			{:else if body}
				<article data-testid="commentBody" class={classes.plain()}>{body}</article>
			{/if}
			{#if !editor}
				<Reactions
					{reactions}
					{subjectUri}
					{subjectCid}
					{knot}
					onchange={onreactionschange}
					class={classes.reactions()}
				/>
			{/if}
		</div>
	</div>
{/if}
