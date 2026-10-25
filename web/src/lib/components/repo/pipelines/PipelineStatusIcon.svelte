<script module lang="ts">
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { tv, type VariantProps } from "tailwind-variants";
	import Check from "$icon/check";
	import CircleDashed from "$icon/circle-dashed";
	import CirclePause from "$icon/circle-pause";
	import CircleSlash from "$icon/circle-slash";
	import ClockAlert from "$icon/clock-alert";
	import RefreshCw from "$icon/refresh-cw";
	import X from "$icon/x";
	import type { PipelineStatus } from "#lib/components/repo/types.ts";

	export const STATUS_ICONS: Record<PipelineStatus, Component<SvelteHTMLElements["svg"]>> = {
		blocked: CirclePause,
		pending: CircleDashed,
		running: RefreshCw,
		success: Check,
		failed: X,
		timeout: ClockAlert,
		cancelled: CircleSlash
	};

	export const pipelineStatusIcon = tv({
		variants: {
			status: {
				blocked: "text-foreground-muted",
				pending: "text-foreground-muted",
				running: "animate-[spin_2s_linear_infinite] text-foreground-warning",
				success: "text-foreground-success",
				failed: "text-foreground-danger",
				timeout: "text-foreground-warning",
				cancelled: "text-foreground-muted"
			}
		}
	});

	export type PipelineStatusIconVariants = VariantProps<typeof pipelineStatusIcon>;
</script>

<script lang="ts">
	import {
		buttonIcon,
		getButtonIconSize,
		type ButtonIconVariants
	} from "#lib/components/ui/Button.svelte";

	interface Props {
		status: PipelineStatus;
		colored?: boolean;
		class?: string;
		size?: ButtonIconVariants["size"];
	}

	let { status, colored = false, class: className, size }: Props = $props();

	const inheritedSize = getButtonIconSize();

	const Icon = $derived(STATUS_ICONS[status]);
	const classes = $derived(
		pipelineStatusIcon({
			status: colored ? status : undefined,
			class: [buttonIcon({ size: size ?? inheritedSize?.() }), className]
		})
	);
</script>

<Icon class={classes} aria-hidden="true" />
