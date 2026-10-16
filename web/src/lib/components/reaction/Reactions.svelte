<script lang="ts">
	import { page } from "$app/state";
	import type { ResourceUri } from "@atcute/lexicons/syntax";
	import { SvelteSet } from "svelte/reactivity";
	import { react, unreact, type ViewerReaction } from "#lib/api/reaction.ts";
	import { cobRefOf } from "#lib/api/cob.ts";
	import type { KnotOrigin } from "#lib/api/syntax.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Reaction from "#lib/components/reaction/Reaction.svelte";
	import ReactionPicker from "#lib/components/reaction/ReactionPicker.svelte";
	import ReactionSummary from "#lib/components/reaction/ReactionSummary.svelte";
	import ReactorList from "#lib/components/reaction/ReactorList.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import {
		withoutViewerReaction,
		upsertViewerReaction,
		viewerReactions,
		type ReactionGroup,
		type ReactionKind
	} from "#lib/components/reaction/reactions.ts";

	interface Props {
		reactions: ReactionGroup[];
		subjectUri: string;
		subjectCid?: string;
		// unset on strings because they live on the pds
		knot?: KnotOrigin;
		class?: string;
		onchange?: (next: ReactionGroup[]) => void;
		showPicker?: boolean;
		alwaysShow?: boolean;
		summarize?: "phone" | "always";
	}

	let {
		reactions,
		subjectUri,
		subjectCid,
		knot,
		class: className = "",
		onchange,
		showPicker = true,
		alwaysShow = false,
		summarize
	}: Props = $props();

	const auth = getAuth();

	let groups = $derived(reactions);
	const pending = new SvelteSet<ReactionKind>();
	let viewing = $state(false);

	const commit = (next: ReactionGroup[]) => {
		groups = next;
		onchange?.(next);
	};

	const setPending = (kind: ReactionKind, on: boolean) => {
		if (on) pending.add(kind);
		else pending.delete(kind);
	};

	const toggle = async (kind: ReactionKind) => {
		const agent = auth.agent;
		const viewer = auth.currentUser;
		if (!agent || !viewer || pending.has(kind)) return;

		const bobbinUrl = page.data.publicConfig?.bobbinUrl;
		const ctx = bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : null;
		const group = groups.find((g) => g.kind === kind);

		setPending(kind, true);
		try {
			if (group?.isReacted) {
				const mine = group.viewerReaction;
				if (mine) {
					await unreact(agent, knot, mine);
					if (ctx) {
						awaitDeletedRecord(ctx, mine.uri as ResourceUri).catch((cause) =>
							console.error("failed to wait for unreaction index", cause)
						);
					}
				}
				commit(
					groups
						.map((g) => (g.kind === kind ? withoutViewerReaction(g, viewer.did) : g))
						.filter((g) => g.count > 0)
				);
			} else {
				const mine = await react(
					agent,
					knot,
					cobRefOf({ uri: subjectUri, cid: subjectCid }),
					kind
				);
				if (ctx) {
					// todo: needs a design pass for surfacing index wait failures
					awaitIndexedOrSaved(ctx, mine).catch((cause) =>
						console.error("failed to wait for reaction index", cause)
					);
				}
				commit(upsertViewerReaction(groups, kind, viewer, mine));
			}
		} catch {
			// leave the rendered state untouched on failure; a reload reconciles it
		} finally {
			setPending(kind, false);
		}
	};

	const canReact = $derived(auth.currentUser !== null);

	const reacted = $derived(viewerReactions(groups));

	const onreacted = (kind: ReactionKind, mine: ViewerReaction) => {
		const viewer = auth.currentUser;
		if (!viewer) return;
		commit(upsertViewerReaction(groups, kind, viewer, mine));
	};

	const onunreacted = (kind: ReactionKind) => {
		const viewer = auth.currentUser;
		if (!viewer) return;
		commit(
			groups
				.map((g) => (g.kind === kind ? withoutViewerReaction(g, viewer.did) : g))
				.filter((g) => g.count > 0)
		);
	};

	const pickerAlways = $derived(alwaysShow && canReact && showPicker);
</script>

{#snippet picker()}
	<ReactionPicker {subjectUri} {subjectCid} {knot} {reacted} {onreacted} {onunreacted} />
{/snippet}

{#if groups.length || pickerAlways}
	{#if summarize !== "always"}
		<div
			class={["flex flex-wrap items-center gap-2xs", summarize && "max-sm:hidden", className]}
		>
			{#each groups as reaction (reaction.kind)}
				<Reaction
					{reaction}
					ontoggle={canReact ? () => toggle(reaction.kind) : undefined}
					pending={pending.has(reaction.kind)}
					onhold={() => (viewing = true)}
				/>
			{/each}
			{#if canReact && showPicker}
				{@render picker()}
			{/if}
		</div>
	{/if}
	{#if summarize}
		<div class={["flex", summarize !== "always" && "sm:hidden", className]}>
			{#if groups.length}
				<ReactionSummary
					reactions={groups}
					viewerDid={auth.currentUser?.did}
					ontoggle={canReact ? toggle : undefined}
					{pending}
					canAdd={canReact && showPicker}
				/>
			{:else if canReact && showPicker}
				{@render picker()}
			{/if}
		</div>
	{/if}
	<Modal bind:open={viewing} title="Reactions">
		<ReactorList reactions={groups} />
	</Modal>
{/if}
