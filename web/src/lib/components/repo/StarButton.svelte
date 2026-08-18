<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import Star from "$icon/star";
	import { getAuth } from "$lib/auth.svelte";
	import { loginWithReturn } from "$lib/auth/guards";
	import { createStar, deleteStar } from "$lib/api/graph";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup from "$lib/components/ui/ButtonGroup.svelte";
	import { getProfileCounts } from "$lib/components/profile/counts.svelte";
	import { createOptimisticRelation, createOptimisticCount } from "$lib/optimistic.svelte";
	import { formatCount } from "$lib/format";

	interface Props {
		repoDid: string;
		repoOwnerHandle: string;
		repoName: string;
		initialCount?: number;
		initialRkey?: string | null;
		insetShadow?: boolean;
	}

	let {
		repoDid,
		repoOwnerHandle,
		repoName,
		initialCount,
		initialRkey,
		insetShadow = true
	}: Props = $props();

	const auth = getAuth();
	const profileCounts = getProfileCounts();
	const signedIn = $derived(Boolean(auth.currentDid));
	const relation = createOptimisticRelation({
		key: () => `${auth.currentDid ?? ""}:${repoDid}`,
		loadedRkey: () => initialRkey
	});
	const starCount = createOptimisticCount({
		key: () => repoDid,
		loaded: () => initialCount
	});

	const starred = $derived(relation.active);
	const failed = $derived(relation.failed || starCount.failed);
	// if signed out, sends you to log in first, then back here
	const loginHref = $derived(
		resolve(loginWithReturn(page.url.pathname + page.url.search) as "/login")
	);
	const starsHref = $derived(resolve(`/${repoOwnerHandle}/${repoName}/stars` as "/"));

	const toggle = async () => {
		const agent = auth.agent;
		if (!agent || !relation.known || relation.loading || !repoDid) return;
		relation.begin();
		starCount.resetFailure();
		try {
			if (relation.active && relation.rkey) {
				await deleteStar(agent, relation.rkey);
				relation.deleted();
				starCount.adjust(-1);
				profileCounts?.adjust(agent.sub, "stars", -1);
			} else {
				const rkey = await createStar(agent, repoDid);
				relation.created(rkey);
				starCount.adjust(1);
				profileCounts?.adjust(agent.sub, "stars", 1);
			}
		} catch {
			relation.fail();
			starCount.fail();
		}
	};
</script>

<div class="flex flex-1 flex-col items-start">
	<ButtonGroup class="w-full">
		<Button
			variant="default"
			size="small"
			{insetShadow}
			href={signedIn ? undefined : loginHref}
			loading={relation.loading}
			disabled={signedIn && (!relation.known || !repoDid)}
			onclick={signedIn ? toggle : undefined}
			class="flex-1"
		>
			<Star
				class={`size-4 shrink-0 ${starred ? "[&_path]:fill-[currentColor]" : ""}`}
				aria-hidden="true"
			/>
			<span>{starred ? "Unstar" : "Star"}</span>
		</Button>
		<Button href={starsHref} variant="ghost" size="small" title="Starred by">
			{formatCount(starCount.value)}
		</Button>
	</ButtonGroup>
	{#if failed}
		<p class="mt-1 typography-paragraph-small text-foreground-danger">
			Something went wrong. Try again.
		</p>
	{/if}
</div>
