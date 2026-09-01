<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import Star from "$icon/star";
	import StarOff from "$icon/star-off";
	import TriangleAlert from "$icon/triangle-alert";
	import { getAuth } from "$lib/auth.svelte";
	import { loginWithReturn } from "$lib/auth/guards";
	import { createStar, deleteStar } from "$lib/api/graph";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup from "$lib/components/ui/ButtonGroup.svelte";
	import Tooltip from "$lib/components/ui/Tooltip.svelte";
	import { getProfileCounts } from "$lib/components/profile/counts.svelte";
	import { createOptimisticRelation, createOptimisticCount } from "$lib/optimistic.svelte";
	import { formatCount } from "$lib/format";
	import Bones from "$lib/components/ui/Bones.svelte";
	import { CROSSFADE_DURATION, CROSSFADE_EASING } from "$lib/motion/spring";
	import { prefersReducedMotion } from "svelte/motion";
	import uiLoadingprimitivesCount from "$lib/bones/ui-loadingprimitives--count.bones.json";
	import type { StarChange } from "$lib/components/profile/types";
	import type { RepoCounts } from "./types";

	interface Props {
		repoDid: string;
		repoOwnerHandle: string;
		repoName: string;
		initialCount?: number | RepoCounts | Promise<number> | Promise<RepoCounts>;
		initialRkey?: string | null | Promise<string | null>;
		insetShadow?: boolean;
		onCommit?: (change: StarChange) => void;
	}
	let {
		repoDid,
		repoOwnerHandle,
		repoName,
		initialCount,
		initialRkey,
		insetShadow = true,
		onCommit
	}: Props = $props();

	const auth = getAuth();
	const profileCounts = getProfileCounts();
	const signedIn = $derived(Boolean(auth.currentDid));
	let loadedRkey = $state<string | null | undefined>();
	$effect(() => {
		if (initialRkey instanceof Promise) {
			loadedRkey = undefined;
			void initialRkey
				.then((rkey) => {
					loadedRkey = rkey;
				})
				.catch(() => {
					loadedRkey = null;
				});
		} else {
			loadedRkey = initialRkey;
		}
	});

	let loadedCount = $state<number | undefined>();
	$effect(() => {
		if (initialCount instanceof Promise) {
			loadedCount = undefined;
			void (initialCount as Promise<number | RepoCounts>)
				.then((val: number | RepoCounts) => {
					loadedCount = typeof val === "number" ? val : (val?.stars ?? 0);
				})
				.catch(() => {
					loadedCount = 0;
				});
		} else if (typeof initialCount === "number") {
			loadedCount = initialCount;
		} else if (typeof initialCount === "object" && initialCount !== null) {
			loadedCount = (initialCount as RepoCounts).stars;
		} else {
			loadedCount = undefined;
		}
	});

	const relation = createOptimisticRelation({
		key: () => `${auth.currentDid ?? ""}:${repoDid}`,
		loadedRkey: () => loadedRkey
	});
	const starCount = createOptimisticCount({
		key: () => repoDid,
		loaded: () => loadedCount
	});
	const starred = $derived(relation.active);
	const failed = $derived(relation.failed || starCount.failed);
	$effect(() => {
		if (!failed) return;
		const timer = setTimeout(() => {
			relation.resetFailure();
			starCount.resetFailure();
		}, 2000);
		return () => clearTimeout(timer);
	});
	// if signed out, sends you to log in first, then back here
	const loginHref = $derived(
		resolve(loginWithReturn(page.url.pathname + page.url.search) as "/login")
	);
	const starsHref = $derived(resolve(`/${repoOwnerHandle}/${repoName}/stars` as "/"));
	const fade = $derived(prefersReducedMotion.current ? 0 : CROSSFADE_DURATION);
	const face = $derived(failed ? "err" : starred ? "on" : "off");

	const toggle = async () => {
		const agent = auth.agent;
		if (!agent || !relation.known || relation.loading || !repoDid) return;
		// every read happens before begin(), which flips the relation to the intended state
		const wasStarred = relation.active;
		const existingRkey = relation.rkey;
		const delta = wasStarred ? -1 : 1;
		const undo = wasStarred ? 1 : -1;
		relation.begin(!wasStarred);
		starCount.resetFailure();
		starCount.adjust(delta);
		profileCounts?.adjust(agent.sub, "stars", delta);
		try {
			if (wasStarred && existingRkey) {
				await deleteStar(agent, existingRkey);
				relation.deleted();
				onCommit?.({ viewerDid: agent.sub, repoDid, starred: false, rkey: null, delta });
			} else {
				const rkey = await createStar(agent, repoDid);
				relation.created(rkey);
				onCommit?.({ viewerDid: agent.sub, repoDid, starred: true, rkey, delta });
			}
		} catch {
			relation.fail();
			starCount.adjust(undo);
			starCount.fail();
			profileCounts?.adjust(agent.sub, "stars", undo);
		}
	};
</script>

<div class="flex flex-1 flex-col items-start">
	<Tooltip content="Something went wrong. Try again." disabled={!failed} class="w-full">
		<ButtonGroup class="w-full">
			<Button
				variant={failed ? "danger" : "default"}
				size="small"
				{insetShadow}
				href={signedIn ? undefined : loginHref}
				disabled={signedIn && (!relation.known || !repoDid)}
				aria-busy={relation.loading}
				onclick={signedIn ? toggle : undefined}
				class="min-w-20 flex-1"
				style="--swap: {fade}ms; --swap-ease: {CROSSFADE_EASING}"
			>
				<span class="faces grid size-4 shrink-0" data-face={face} aria-hidden="true">
					<Star class="face off size-4" />
					<StarOff class="face on size-4" />
					<TriangleAlert class="face err size-4" />
				</span>
				<span class="labels" data-on={starred} aria-hidden="true">
					<span class="label off">Star</span>
					<span class="label on">Unstar</span>
				</span>
				<span class="sr-only">{starred ? "Unstar" : "Star"}</span>
			</Button>
			<Button href={starsHref} variant="ghost" size="small" title="Starred by">
				{#if loadedCount === undefined}
					<Bones
						capture={uiLoadingprimitivesCount}
						class="inline-block w-8 align-middle"
					/>
				{:else}
					{formatCount(starCount.value)}
				{/if}
			</Button>
		</ButtonGroup>
	</Tooltip>
</div>

<style>
	/* the three faces share one grid cell, so the icon never nudges the label as they swap */
	.faces :global(.face) {
		grid-column: 1;
		grid-row: 1;
		opacity: 0;
		scale: 0.92;
		filter: blur(1px);
		transition:
			opacity var(--swap) var(--swap-ease),
			scale var(--swap) var(--swap-ease),
			filter var(--swap) var(--swap-ease);
	}

	.faces[data-face="off"] :global(.off),
	.faces[data-face="on"] :global(.on),
	.faces[data-face="err"] :global(.err) {
		opacity: 1;
		scale: 1;
		filter: blur(0);
	}

	/* only the visible word is in flow, so the box hugs it and the gap next to the icon
	   stays honest; the button's min-width holds the widest arrangement so nothing beside
	   it moves. keep that min-width in step if the labels ever change. */
	.labels {
		position: relative;
	}

	.label {
		display: block;
		white-space: nowrap;
		opacity: 0;
		translate: 0 3px;
		filter: blur(1px);
		transition:
			opacity var(--swap) var(--swap-ease),
			translate var(--swap) var(--swap-ease),
			filter var(--swap) var(--swap-ease);
	}

	.labels[data-on="false"] .on,
	.labels[data-on="true"] .off {
		position: absolute;
		top: 0;
		left: 0;
	}

	.labels[data-on="false"] .off,
	.labels[data-on="true"] .on {
		opacity: 1;
		translate: 0 0;
		filter: blur(0);
	}
</style>
