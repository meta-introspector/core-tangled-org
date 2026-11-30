<script module lang="ts">
	import type { Component } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { tv } from "tailwind-variants";
	import Check from "$icon/check";
	import StatusPending from "$icon/status-pending";
	import StatusBlocked from "$icon/status-blocked";
	import StatusCancelled from "$icon/status-cancelled";
	import StatusTimeout from "$icon/status-timeout";
	import Reload from "$icon/reload";
	import Cross from "$icon/cross";
	import type { PipelineStatus } from "#lib/components/repo/types.ts";

	export const STATUS_ICONS: Record<PipelineStatus, Component<SvelteHTMLElements["svg"]>> = {
		blocked: StatusBlocked,
		pending: StatusPending,
		running: Reload,
		success: Check,
		failed: Cross,
		timeout: StatusTimeout,
		cancelled: StatusCancelled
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
