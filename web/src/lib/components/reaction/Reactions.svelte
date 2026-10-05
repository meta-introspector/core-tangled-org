<script lang="ts">
	import { page } from "$app/state";
	import type { ResourceUri } from "@atcute/lexicons/syntax";
	import { SvelteSet } from "svelte/reactivity";
	import { react, unreact, type ViewerReaction } from "$lib/api/reaction";
	import { cobRefOf } from "$lib/api/cob";
	import type { KnotOrigin } from "$lib/api/syntax";
	import { createBobbinClient } from "$lib/api/client";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "$lib/api/awaitRecord";
	import { getAuth } from "$lib/auth.svelte";
	import Reaction from "$lib/components/reaction/Reaction.svelte";
	import ReactionPicker from "$lib/components/reaction/ReactionPicker.svelte";
	import ReactorList from "$lib/components/reaction/ReactorList.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import {
		withViewerReaction,
		withoutViewerReaction,
		upsertViewerReaction,
		viewerReactions,
		type ReactionGroup,
		type ReactionKind
	} from "$lib/components/reaction/reactions";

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
	}

	let {
		reactions,
		subjectUri,
		subjectCid,
		knot,
		class: className = "",
		onchange,
		showPicker = true,
		alwaysShow = false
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

	const toggle = async (group: ReactionGroup) => {
		const agent = auth.agent;
		const viewer = auth.currentUser;
		if (!agent || !viewer || pending.has(group.kind)) return;

		const bobbinUrl = page.data.publicConfig?.bobbinUrl;
		const ctx = bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : null;

		setPending(group.kind, true);
		try {
			if (group.isReacted) {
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
						.map((g) =>
							g.kind === group.kind ? withoutViewerReaction(g, viewer.did) : g
						)
						.filter((g) => g.count > 0)
				);
			} else {
				const mine = await react(
					agent,
					knot,
					cobRefOf({ uri: subjectUri, cid: subjectCid }),
					group.kind
				);
				if (ctx) {
					// todo: needs a design pass for surfacing index wait failures
					awaitIndexedOrSaved(ctx, mine).catch((cause) =>
						console.error("failed to wait for reaction index", cause)
					);
				}
				commit(
					groups.map((g) =>
						g.kind === group.kind ? withViewerReaction(g, viewer, mine) : g
					)
				);
			}
		} catch {
			// leave the rendered state untouched on failure; a reload reconciles it
		} finally {
			setPending(group.kind, false);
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

{#if groups.length || pickerAlways}
	<div class={`flex flex-wrap items-center gap-2xs ${className}`}>
		{#each groups as reaction (reaction.kind)}
			<Reaction
				{reaction}
				ontoggle={canReact ? () => toggle(reaction) : undefined}
				pending={pending.has(reaction.kind)}
				onhold={() => (viewing = true)}
			/>
		{/each}
		{#if canReact && showPicker}
			<ReactionPicker {subjectUri} {subjectCid} {knot} {reacted} {onreacted} {onunreacted} />
		{/if}
	</div>
	<Modal bind:open={viewing} title="Reactions">
		<ReactorList reactions={groups} />
	</Modal>
{/if}
