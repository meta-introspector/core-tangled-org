<script lang="ts">
	import { now as tidNow } from "@atcute/tid";
	import SmilePlus from "$icon/smile-plus";
	import { createAction } from "$lib/action.svelte";
	import { putReaction, deleteReaction, reactionRecord } from "$lib/api/reaction";
	import { getAuth } from "$lib/auth.svelte";
	import type { ReactionRecord } from "$lib/api/reaction";
	import Button from "$lib/components/ui/Button.svelte";
	import { ORDERED_REACTION_KINDS, type ReactionKind } from "./reactions";
	import { normalizeEmoji } from "$lib/emoji/emoji";
	import { frequentEmoji, recordEmojiUse } from "$lib/emoji/recents.svelte";
	import EmojiPicker from "$lib/components/ui/EmojiPicker.svelte";
	import { DEFAULT_REACTION_KINDS, type ReactionKind } from "./reactions";

	interface Props {
		subjectUri: string;
		// kinds the viewer reacted with, mapped to their record's rkey so a repeat pick deletes it
		reacted?: Map<ReactionKind, string>;
		onreacted?: (kind: ReactionKind, rkey: string) => void;
		onunreacted?: (kind: ReactionKind) => void;
	}

	let { subjectUri, reacted, onreacted, onunreacted }: Props = $props();

	const auth = getAuth();

	const rawId = $props.id();
	const popoverId = `reaction-picker-${rawId.replace(/[^a-zA-Z0-9]/g, "")}`;
	const anchorName = `--${popoverId}`;

	let panel = $state<HTMLElement>();
	let open = $state(false);

	const selected = $derived([...(reacted?.keys() ?? [])]);
	const frequent = $derived(frequentEmoji([...DEFAULT_REACTION_KINDS]));

	const pick = createAction(async (raw: string) => {
		const agent = auth?.agent;
		if (!agent) return;

		const kind = normalizeEmoji(raw);
		const existingRkey = reacted?.get(kind);
		if (existingRkey) {
			await deleteReaction(agent, existingRkey);
			onunreacted?.(kind);
		} else {
			const rkey = tidNow();
			await putReaction(agent, rkey, reactionRecord(subjectUri, kind));
			recordEmojiUse(kind);
			onreacted?.(kind, rkey);
		}
		panel?.hidePopover();
	});

	const handlePick = (char: string) => {
		if (!pick.loading) void pick.run(char);
	};
</script>

<button
	type="button"
	popovertarget={popoverId}
	style={`anchor-name: ${anchorName}`}
	aria-label="Add reaction"
	class="flex cursor-pointer items-center justify-center rounded-sm py-2 text-foreground-subtle transition hover:text-foreground-default"
>
	<SmilePlus class="size-3.5" />
</button>

<div
	bind:this={panel}
	id={popoverId}
	popover="auto"
	ontoggle={(event: ToggleEvent) => (open = event.newState === "open")}
	style={`position-anchor: ${anchorName}`}
	class="reaction-picker-panel fixed inset-auto m-0 hidden h-fit max-h-[min(22rem,calc(100dvh-1rem))] popover-transition rounded-sm border border-border-default bg-background-default p-0 text-foreground-default shadow-regular open:flex dark:shadow-none"
>
	<!-- mounting only while open keeps the emoji dataset off the wire for anyone who never
	     opens a picker, and starts every visit at the top of the list -->
	{#if open}
		<EmojiPicker
			autofocus
			onpick={handlePick}
			{selected}
			{frequent}
			busy={pick.loading}
			onclose={() => panel?.hidePopover()}
		/>
	{/if}
</div>

<style>
	/* anchor positioning went Baseline in early 2026; without it the popover falls back to the
	   UA's centred position, the same trade-off Dropdown already takes. */
	@supports (position-area: bottom) and (position-try: flip-block) {
		.reaction-picker-panel {
			margin-top: 0.25rem;
			position-area: block-end span-inline-end;
			position-try: flip-block;
		}
	}
</style>
