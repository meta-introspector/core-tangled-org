<script lang="ts">
	import Avatar, {
		avatarSizeClass,
		avatarSizePx,
		type AvatarSize
	} from "#lib/components/ui/Avatar.svelte";
	import ShieldFill from "$icon/shield-fill";
	import ShieldFillLeft from "$icon/shield-fill-left";
	import ShieldFillRight from "$icon/shield-fill-right";
	import { createVouchBadge } from "#lib/components/profile/vouchBadge.svelte.ts";
	import type { NetworkVouchItem } from "#lib/api/graph.ts";
	import { POP_DURATION, popEasing } from "#lib/motion/spring.ts";
	import { prefersReducedMotion } from "svelte/motion";
	import { fade, scale } from "svelte/transition";
	import { cn } from "tailwind-variants";

	interface Props {
		did: string;
		avatarCid?: string | null;
		src?: string;
		handle?: string;
		size?: AvatarSize;
		pixels?: number;
		loading?: "lazy" | "eager";
		class?: string;
		preview?: readonly NetworkVouchItem[];
	}

	let {
		did,
		avatarCid,
		src,
		handle,
		size = "regular",
		pixels,
		loading,
		class: className = "",
		preview
	}: Props = $props();

	const sizeClass = $derived(avatarSizeClass[size]);
	const badge = createVouchBadge(
		() => did,
		() => preview
	);
	const shown = $derived.by(() => {
		const states = {
			"direct-vouch": [ShieldFill, "text-green-500", "Directly vouched"],
			"direct-denounce": [ShieldFill, "text-red-500", "Directly denounced"],
			mixed: [ShieldFill, "text-amber-400", "Mixed network vouches"],
			"indirect-vouch": [ShieldFillLeft, "text-green-500", "Vouched by your network"],
			"indirect-denounce": [ShieldFillRight, "text-red-500", "Denounced by your network"]
		} as const;
		return !badge.loading && badge.state ? states[badge.state] : null;
	});

	const arrive = (node: Element) =>
		prefersReducedMotion.current
			? fade(node, { duration: POP_DURATION })
			: scale(node, { start: 0.4, duration: POP_DURATION, easing: popEasing });
</script>

<span class={cn("relative inline-flex shrink-0", sizeClass, className)}>
	<Avatar
		{did}
		{avatarCid}
		{src}
		{handle}
		size="full"
		pixels={pixels ?? avatarSizePx[size]}
		{loading}
	/>
	{#if shown}
		{@const Icon = shown[0]}
		<span
			class="pointer-events-none absolute -right-0.5 -bottom-0.5 size-1/2 text-white dark:text-gray-900"
			role="img"
			aria-label={shown[2]}
			in:arrive
		>
			<ShieldFill class="absolute inset-0 size-full" aria-hidden="true" />
			<Icon class={cn("relative size-full", shown[1])} aria-hidden="true" />
		</span>
	{/if}
</span>
