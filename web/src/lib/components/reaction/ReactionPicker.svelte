<script lang="ts">
	import { page } from "$app/state";
	import { now as tidNow } from "@atcute/tid";
	import SmilePlus from "$icon/smile-plus";
	import { createAction } from "$lib/action.svelte";
	import { putReaction, deleteReaction } from "$lib/api/reaction";
	import { createBobbinClient } from "$lib/api/client";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "$lib/api/awaitRecord";
	import { getAuth } from "$lib/auth.svelte";
	import type { ReactionRecord } from "$lib/api/reaction";
	import Button from "$lib/components/ui/Button.svelte";
	import { ORDERED_REACTION_KINDS, type ReactionKind } from "$lib/components/reaction/reactions";
	import Dropdown, { type DropdownVariants } from "$lib/components/ui/Dropdown.svelte";
	import type { PopoverOrigin } from "$lib/components/ui/popover.svelte";

	interface Props {
		subjectUri: string;
		reacted?: Map<ReactionKind, string>;
		onreacted?: (kind: ReactionKind, rkey: string) => void;
		onunreacted?: (kind: ReactionKind) => void;
		dropdownAlign?: DropdownVariants["align"];
		dropdownOrigin?: PopoverOrigin;
		triggerClass?: string;
	}

	let {
		subjectUri,
		reacted,
		onreacted,
		onunreacted,
		dropdownAlign,
		dropdownOrigin,
		triggerClass
	}: Props = $props();

	const auth = getAuth();

	let panel = $state<HTMLElement>();

	const pick = createAction(async (kind: ReactionKind) => {
		const agent = auth?.agent;
		if (!agent) return;

		const bobbinUrl = page.data.publicConfig?.bobbinUrl;
		const ctx = bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : null;

		const existingRkey = reacted?.get(kind);
		if (existingRkey) {
			const { uri } = await deleteReaction(agent, existingRkey);
			onunreacted?.(kind);
			if (ctx) {
				awaitDeletedRecord(ctx, uri).catch((cause) =>
					console.error("failed to wait for unreaction index", cause)
				);
			}
		} else {
			const rkey = tidNow();
			const record: ReactionRecord = {
				$type: "sh.tangled.feed.reaction",
				subject: subjectUri as ReactionRecord["subject"],
				reaction: kind,
				createdAt: new Date().toISOString()
			};
			const written = await putReaction(agent, rkey, record);
			onreacted?.(kind, rkey);
			if (ctx) {
				// todo: needs a design pass for surfacing index wait failures
				awaitIndexedOrSaved(ctx, written).catch((cause) =>
					console.error("failed to wait for reaction index", cause)
				);
			}
		}
		panel?.hidePopover();
	});

	const handlePick = (kind: ReactionKind) => {
		if (!pick.loading) void pick.run(kind);
	};
</script>

<Dropdown
	square
	variant="button"
	buttonVariant="ghost"
	size="small"
	label="React"
	title="React"
	menuClass="w-fit"
	align={dropdownAlign}
	origin={dropdownOrigin}
	{triggerClass}
>
	{#snippet trigger()}
		<SmilePlus class="size-3.5" />
	{/snippet}

	<div class="grid grid-cols-4">
		{#each ORDERED_REACTION_KINDS as kind (kind)}
			<Button
				variant="ghost"
				class="[--btn-radius:0.25rem]"
				aria-label={`React with ${kind}`}
				aria-pressed={reacted?.has(kind) ?? false}
				disabled={pick.loading}
				onclick={() => handlePick(kind)}
			>
				<span class="typography-paragraph-regular leading-none">{kind}</span>
			</Button>
		{/each}
	</div>
</Dropdown>
