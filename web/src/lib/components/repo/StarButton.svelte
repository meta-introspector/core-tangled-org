<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import Star from "$icon/star";
	import TriangleAlert from "$icon/triangle-alert";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { loginHrefFor } from "#lib/auth/guards.ts";
	import { createStar, deleteStar, type StarSubject } from "#lib/api/graph.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { cn } from "tailwind-variants";
	import Button, { button } from "#lib/components/ui/Button.svelte";
	import ButtonGroup from "#lib/components/ui/ButtonGroup.svelte";
	import Tooltip from "#lib/components/ui/Tooltip.svelte";
	import { getProfileCounts } from "#lib/components/profile/counts.svelte.ts";
	import {
		createOptimisticCount,
		createOptimisticRelation,
		resetFailureSoon,
		seededValue
	} from "#lib/optimistic.svelte.ts";
	import { formatCount } from "#lib/format.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import ToggleFaces from "#lib/components/ui/ToggleFaces.svelte";
	import bonesLoadingprimitivesCount from "#lib/bones/bones-loadingprimitives--count.bones.json";
	import type { StarChange } from "#lib/components/profile/types.ts";
	import type { RepoCounts } from "#lib/components/repo/types.ts";

	interface Props {
		subject: StarSubject;
		initialCount?: number | RepoCounts | Promise<number> | Promise<RepoCounts>;
		initialRkey?: string | null | Promise<string | null>;
		count?: "always" | "wide" | "never";
		size?: "small" | "regular";
		onAdjust?: (delta: number) => void;
		onCommit?: (change: StarChange) => void;
		class?: string;
	}
	let {
		subject,
		initialCount,
		initialRkey,
		count = "always",
		size = "regular",
		onAdjust,
		onCommit,
		class: className = ""
	}: Props = $props();

	const subjectKey = $derived(subject.kind === "repo" ? subject.did : subject.uri);

	const auth = getAuth();
	const profileCounts = getProfileCounts();
	const signedIn = $derived(Boolean(auth.currentDid));
	const initialRkeySync = (
		val: string | null | Promise<string | null> | undefined
	): string | null | undefined => (typeof val === "string" || val === null ? val : undefined);

	const initialCountSync = (
		val: number | RepoCounts | Promise<number> | Promise<RepoCounts> | undefined
	): number | undefined => {
		if (typeof val === "number") return val;
		if (typeof val === "object" && val !== null && !("then" in (val as unknown as object))) {
			return (val as RepoCounts).stars;
		}
		return undefined;
	};

	const rkeySeed = seededValue(() => initialRkey, initialRkeySync, null);
	const countSeed = seededValue(() => initialCount, initialCountSync, 0);
	const loadedRkey = $derived(rkeySeed.value);
	const loadedCount = $derived(countSeed.value);

	const relation = createOptimisticRelation({
		key: () => `${auth.currentDid ?? ""}:${subjectKey}`,
		loadedRkey: () => loadedRkey
	});
	const starCount = createOptimisticCount({
		key: () => subjectKey,
		loaded: () => loadedCount
	});
	const starred = $derived(relation.active);
	const failed = $derived(relation.failed || starCount.failed);
	resetFailureSoon(
		() => failed,
		() => {
			relation.resetFailure();
			starCount.resetFailure();
		}
	);
	// a count segment is at least square, so a short count, linked or not, matches the
	// fork count beside it
	const countWidth = $derived(size === "small" ? "min-w-7" : "min-w-8");
	const loginHref = $derived(loginHrefFor(page.url));
	const starsHref = $derived(
		subject.kind === "repo" && subject.ownerHandle && subject.name
			? resolve(`/${subject.ownerHandle}/${subject.name}/stars` as "/")
			: undefined
	);

	const toggle = async () => {
		const agent = auth.agent;
		if (!agent || !relation.known || relation.loading || !subjectKey) return;
		const wasStarred = relation.active;
		const existingRkey = relation.rkey;
		const delta = wasStarred ? -1 : 1;
		const undo = wasStarred ? 1 : -1;
		relation.begin(!wasStarred);
		starCount.resetFailure();
		starCount.adjust(delta);
		onAdjust?.(delta);
		if (subject.kind === "repo") {
			profileCounts?.adjust(agent.sub, "stars", delta);
		}
		const bobbinUrl = page.data.publicConfig?.bobbinUrl;
		const ctx = bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : null;
		try {
			if (wasStarred && existingRkey) {
				const { uri } = await deleteStar(agent, existingRkey);
				relation.deleted();
				if (ctx) {
					awaitDeletedRecord(ctx, uri).catch((cause) =>
						console.error("failed to wait for unstar index", cause)
					);
				}
				if (subject.kind === "repo") {
					onCommit?.({
						viewerDid: agent.sub,
						repoDid: subject.did,
						starred: false,
						rkey: null,
						delta
					});
				}
			} else {
				const written = await createStar(agent, subject);
				const rkey = written.rkey;
				relation.created(rkey);
				if (ctx) {
					// todo: needs a design pass for surfacing index wait failures
					awaitIndexedOrSaved(ctx, written).catch((cause) =>
						console.error("failed to wait for star index", cause)
					);
				}
				if (subject.kind === "repo") {
					onCommit?.({
						viewerDid: agent.sub,
						repoDid: subject.did,
						starred: true,
						rkey,
						delta
					});
				}
			}
		} catch {
			relation.fail();
			starCount.adjust(undo);
			onAdjust?.(undo);
			starCount.fail();
			if (subject.kind === "repo") {
				profileCounts?.adjust(agent.sub, "stars", undo);
			}
		}
	};
</script>

<div class={["flex flex-col items-start font-normal", className]}>
	<Tooltip content="Something went wrong. Try again." disabled={!failed} class="w-full">
		<ButtonGroup class="w-full">
			<Button
				data-testid="star"
				data-starred={starred}
				data-failed={failed}
				variant={failed ? "danger" : "default"}
				href={signedIn ? undefined : loginHref}
				disabled={signedIn && (!relation.known || !subjectKey)}
				aria-busy={relation.loading}
				onclick={signedIn ? toggle : undefined}
				{size}
				class="flex-1 {size === 'small' ? 'min-w-19' : 'min-w-22'} {count === 'wide'
					? 'max-sm:[--btn-radius-r:var(--btn-radius)]!'
					: ''}"
			>
				<ToggleFaces on={starred} {failed} size="small" offLabel="Star" onLabel="Starred">
					{#snippet off(cls)}
						<Star class={cls} />
					{/snippet}
					{#snippet onIcon(cls)}
						<Star class={[cls, "[&_path]:fill-current"]} />
					{/snippet}
					{#snippet err(cls)}
						<TriangleAlert class={cls} />
					{/snippet}
				</ToggleFaces>
			</Button>
			{#if count !== "never" && starsHref && loadedCount !== undefined && starCount.value > 0}
				<Button
					href={starsHref}
					variant="ghost"
					{size}
					title="Starred by"
					class={cn(countWidth, count === "wide" && "max-sm:hidden")}
				>
					{formatCount(starCount.value)}
				</Button>
			{:else if count !== "never"}
				<!-- no stargazers to list (or no list for this subject), so the count is only text -->
				<span
					data-variant="ghost"
					class={button({
						variant: "ghost",
						size,
						class: [
							"cursor-default select-text hover:bg-transparent active:scale-100",
							countWidth,
							count === "wide" && "max-sm:hidden"
						]
					})}
				>
					{#if loadedCount === undefined}
						<Bones
							capture={bonesLoadingprimitivesCount}
							class="inline-block w-8 align-middle"
						/>
					{:else}
						{formatCount(starCount.value)}
					{/if}
				</span>
			{/if}
		</ButtonGroup>
	</Tooltip>
</div>
