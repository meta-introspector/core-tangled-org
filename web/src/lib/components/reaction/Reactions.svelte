<script lang="ts">
	import { page } from "$app/state";
	import { SvelteSet } from "svelte/reactivity";
	import type { KnotOrigin } from "#lib/api/syntax.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Reaction from "#lib/components/reaction/Reaction.svelte";
	import ReactionPicker from "#lib/components/reaction/ReactionPicker.svelte";
	import ReactionSummary from "#lib/components/reaction/ReactionSummary.svelte";
	import ReactorList from "#lib/components/reaction/ReactorList.svelte";
	import { createOptimisticReactions } from "#lib/components/reaction/reactions.svelte.ts";
	import Modal from "#lib/components/ui/Modal.svelte";
	import {
		toggleReaction,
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

	const held = createOptimisticReactions({
		loaded: (uri) => (uri === subjectUri ? reactions : undefined),
		viewer: () => auth?.currentUser ?? null
	});
	const groups = $derived(held.of(subjectUri));
	const pending = new SvelteSet<ReactionKind>();
	const failed = new SvelteSet<ReactionKind>();
	let viewing = $state(false);

	const commit = (next: ReactionGroup[]) => {
		held.set(subjectUri, next);
		onchange?.(next);
	};

	$effect(() => {
		if (!failed.size) return;
		const timer = setTimeout(() => failed.clear(), 2000);
		return () => clearTimeout(timer);
	});

	const toggle = async (kind: ReactionKind) => {
		const agent = auth.agent;
		const viewer = auth.currentUser;
		if (!agent || !viewer || pending.has(kind)) return;

		const bobbinUrl = page.data.publicConfig?.bobbinUrl;
		pending.add(kind);
		failed.delete(kind);
		try {
			await toggleReaction({
				agent,
				knot,
				subject: { uri: subjectUri, cid: subjectCid },
				kind,
				viewer,
				bobbin: bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : null,
				groups: () => groups,
				commit
			});
		} catch {
			failed.add(kind);
		} finally {
			pending.delete(kind);
		}
	};

	const canReact = $derived(auth.currentUser !== null);

	const pickerAlways = $derived(alwaysShow && canReact && showPicker);
</script>

{#snippet picker()}
	<ReactionPicker {subjectUri} {subjectCid} {knot} {groups} onchange={commit} />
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
					failed={failed.has(reaction.kind)}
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
					{failed}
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
