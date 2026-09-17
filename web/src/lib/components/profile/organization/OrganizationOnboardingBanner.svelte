<script lang="ts">
	import { prefersReducedMotion } from "svelte/motion";
	import { fade } from "svelte/transition";
	import { resolve } from "$app/paths";
	import ArrowRight from "$icon/arrow-right";
	import Building2 from "$icon/building-2";
	import X from "$icon/x";
	import Button from "$lib/components/ui/Button.svelte";
	import { EXIT_DURATION } from "$lib/motion/spring";

	interface Props {
		handle: string;
		class?: string;
	}

	let { handle, class: className }: Props = $props();

	let dismissed = $state(false);

	const href = $derived(resolve(`/organizations/${handle}/welcome` as "/"));
	const exit = $derived(prefersReducedMotion.current ? 0 : EXIT_DURATION);
</script>

{#if !dismissed}
	<div
		out:fade={{ duration: exit }}
		class={[
			"flex items-center gap-3 rounded-sm border border-background-info-subtle-hover bg-background-info-subtle p-4",
			className
		]}
	>
		<Building2 class="size-4 shrink-0 text-foreground-info" aria-hidden="true" />
		<p class="min-w-0 flex-1 typography-paragraph-small">
			Finish setting up this organization — add a picture, a description, and a first
			repository.
		</p>
		<Button variant="ghost" size="small" icon={ArrowRight} iconSide="right" {href}>
			Continue
		</Button>
		<Button
			variant="ghost"
			size="small"
			icon={X}
			aria-label="Dismiss"
			onclick={() => (dismissed = true)}
		/>
	</div>
{/if}
