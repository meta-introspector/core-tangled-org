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
	import { resetFailureSoon } from "#lib/optimistic.svelte.ts";
	import { LiveReactions } from "#lib/components/reaction/liveReactions.svelte.ts";
	import {
		loadReactors,
		reactorOf,
		toggleReaction,
		withReactors,
		type ReactionGroup,
		type ReactionKind,
		type Reactor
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

	const live = new LiveReactions({
		get reactions() {
			return reactions;
		},
		get subjectUri() {
			return subjectUri;
		},
		get viewer() {
			return auth.currentUser ? reactorOf(auth.currentUser) : null;
		},
		get bobbinUrl() {
			return page.data.publicConfig?.bobbinUrl;
		},
		onlisted: () => (reactors = null)
	});

	const held = createOptimisticReactions({
		loaded: (uri) => (uri === subjectUri ? live.groups : undefined),
		viewer: () => auth?.currentUser ?? null
	});
	const groups = $derived(held.of(subjectUri));
	const pending = new SvelteSet<ReactionKind>();
	const failed = new SvelteSet<ReactionKind>();
	let viewing = $state(false);

	let reactors = $state<Map<ReactionKind, Reactor[]> | null>(null);
	let loadingReactors = false;
	const openReactors = async () => {
		const bobbinUrl = page.data.publicConfig?.bobbinUrl;
		if (reactors || loadingReactors || !bobbinUrl) return;
		if (groups.every((group) => group.users.length >= group.count)) return;
		loadingReactors = true;
		const full = await loadReactors(createBobbinClient({ serviceUrl: bobbinUrl }), subjectUri);
		loadingReactors = false;
		if (full.size) reactors = full;
	};
	const listed = $derived(
		reactors
			? withReactors(groups, reactors, auth.currentUser ? reactorOf(auth.currentUser) : null)
			: groups
	);
	const view = () => {
		viewing = true;
		void openReactors();
	};

	const commit = (next: ReactionGroup[]) => {
		held.set(subjectUri, next);
		onchange?.(next);
	};

	resetFailureSoon(
		() => failed.size > 0,
		() => failed.clear()
	);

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
					arrivals={live.arrivals[reaction.kind] ?? 0}
					onhold={view}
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
					reactions={listed}
					viewerDid={auth.currentUser?.did}
					ontoggle={canReact ? toggle : undefined}
					{pending}
					{failed}
					canAdd={canReact && showPicker}
					onopen={openReactors}
				/>
			{:else if canReact && showPicker}
				{@render picker()}
			{/if}
		</div>
	{/if}
	<Modal bind:open={viewing} title="Reactions">
		<ReactorList reactions={listed} />
	</Modal>
{/if}
