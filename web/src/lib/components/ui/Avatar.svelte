<script module lang="ts">
	import { tv, type VariantProps } from "tailwind-variants";

	export const avatar = tv({
		base: "shrink-0 rounded-full border border-border-default",
		variants: {
			size: {
				mini: "size-3.25",
				small: "size-4.25",
				regular: "size-5.25",
				large: "size-6.5",
				// for a size off the scale: `full` fills the parent, and a size class
				// passed by the caller replaces it, since tv() merges the two rather
				// than leaving both to fight in the class string
				full: "size-full"
			}
		},
		defaultVariants: {
			size: "regular"
		}
	});

	export type AvatarSize = NonNullable<VariantProps<typeof avatar>["size"]>;

	const sizePx = {
		mini: 13,
		small: 17,
		regular: 21,
		large: 26,
		full: undefined
	} satisfies Record<AvatarSize, number | undefined>;

	export const avatarSizeNames = Object.keys(sizePx) as AvatarSize[];
</script>

<script lang="ts">
	import UserRound from "$icon/user-round";
	import { avatarUrl } from "$lib/avatar";

	interface Props {
		did?: string;
		src?: string;
		handle?: string;
		size?: AvatarSize;
		class?: string;
	}

	let { did, src, handle, size = "regular", class: className = "" }: Props = $props();

	const px = $derived(sizePx[size]);
	const source = $derived(
		src ?? (did ? avatarUrl(did, px === undefined ? undefined : px * 2) : undefined)
	);

	// hidden with a style, not state, a page full of 404s would write state mid-render
	const hide = (event: Event) => {
		(event.currentTarget as HTMLImageElement).style.display = "none";
	};

	// a reused element has to recover from a previous failure
	const show = (event: Event) => {
		(event.currentTarget as HTMLImageElement).style.display = "";
	};
</script>

<span
	class={avatar({
		size,
		class: `relative flex items-center justify-center overflow-hidden bg-background-canvas text-foreground-subtle ${className}`
	})}
	role={handle ? "img" : undefined}
	aria-label={handle ? `${handle}'s avatar` : undefined}
	aria-hidden={handle ? undefined : "true"}
>
	<UserRound class="size-1/2" />
	{#if source}
		<img
			src={source}
			alt=""
			class="absolute inset-0 size-full object-cover"
			onerror={hide}
			onload={show}
		/>
	{/if}
</span>
