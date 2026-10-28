<script lang="ts">
	import Avatar, {
		avatarSizeClass,
		avatarSizePx,
		type AvatarSize
	} from "#lib/components/ui/Avatar.svelte";
	import ShieldDirectVouch from "#lib/components/icons/ShieldDirectVouch.svelte";
	import ShieldDirectDenounce from "#lib/components/icons/ShieldDirectDenounce.svelte";
	import ShieldMixed from "#lib/components/icons/ShieldMixed.svelte";
	import ShieldIndirectVouch from "#lib/components/icons/ShieldIndirectVouch.svelte";
	import ShieldIndirectDenounce from "#lib/components/icons/ShieldIndirectDenounce.svelte";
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
			"direct-vouch": [ShieldDirectVouch, "Directly vouched"],
			"direct-denounce": [ShieldDirectDenounce, "Directly denounced"],
			mixed: [ShieldMixed, "Mixed network vouches"],
			"indirect-vouch": [ShieldIndirectVouch, "Vouched by your network"],
			"indirect-denounce": [ShieldIndirectDenounce, "Denounced by your network"]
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
			aria-label={shown[1]}
			in:arrive
		>
			<Icon class="size-full" aria-hidden="true" />
		</span>
	{/if}
</span>
