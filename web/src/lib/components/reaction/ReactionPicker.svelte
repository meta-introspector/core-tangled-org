<script lang="ts">
	import { page } from "$app/state";
	import type { ResourceUri } from "@atcute/lexicons/syntax";
	import SmilePlus from "$icon/smile-plus";
	import { createAction } from "#lib/action.svelte.ts";
	import { react, unreact, type ViewerReaction } from "#lib/api/reaction.ts";
	import { cobRefOf } from "#lib/api/cob.ts";
	import type { KnotOrigin } from "#lib/api/syntax.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import {
		ORDERED_REACTION_KINDS,
		type ReactionKind
	} from "#lib/components/reaction/reactions.ts";
	import Dropdown, { type DropdownVariants } from "#lib/components/ui/Dropdown.svelte";
	import type { PopoverOrigin } from "#lib/components/ui/popover.svelte.ts";

	interface Props {
		subjectUri: string;
		subjectCid?: string;
		knot?: KnotOrigin;
		reacted?: Map<ReactionKind, ViewerReaction>;
		onreacted?: (kind: ReactionKind, mine: ViewerReaction) => void;
		onunreacted?: (kind: ReactionKind) => void;
		dropdownAlign?: DropdownVariants["align"];
		dropdownOrigin?: PopoverOrigin;
		triggerClass?: string;
	}

	let {
		subjectUri,
		subjectCid,
		knot,
		reacted,
		onreacted,
		onunreacted,
		dropdownAlign,
		dropdownOrigin,
		triggerClass
	}: Props = $props();

	const auth = getAuth();

	let dropdown = $state<ReturnType<typeof Dropdown>>();

	const pick = createAction(async (kind: ReactionKind) => {
		const agent = auth?.agent;
		if (!agent) return;

		const bobbinUrl = page.data.publicConfig?.bobbinUrl;
		const ctx = bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : null;

		const existing = reacted?.get(kind);
		if (existing) {
			await unreact(agent, knot, existing);
			onunreacted?.(kind);
			if (ctx) {
				awaitDeletedRecord(ctx, existing.uri as ResourceUri).catch((cause) =>
					console.error("failed to wait for unreaction index", cause)
				);
			}
		} else {
			const mine = await react(
				agent,
				knot,
				cobRefOf({ uri: subjectUri, cid: subjectCid }),
				kind
			);
			onreacted?.(kind, mine);
			if (ctx) {
				// todo: needs a design pass for surfacing index wait failures
				awaitIndexedOrSaved(ctx, mine).catch((cause) =>
					console.error("failed to wait for reaction index", cause)
				);
			}
		}
		dropdown?.hideMenu();
	});

	const handlePick = (kind: ReactionKind) => {
		if (!pick.loading) void pick.run(kind);
	};
</script>

<Dropdown
	bind:this={dropdown}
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
				data-kind={kind}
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
