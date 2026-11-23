<script lang="ts">
	import type { Component, Snippet } from "svelte";
	import type { SvelteHTMLElements } from "svelte/elements";
	import { getContext } from "svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";

	interface Props {
		checked?: boolean;
		icon?: Component<SvelteHTMLElements["svg"]>;
		class?: string;
		children: Snippet;
	}

	let { checked = $bindable(false), icon: Icon, class: className, children }: Props = $props();

	const registerItem = getContext<((el: HTMLElement) => () => void) | undefined>(
		"dropdown-register"
	);

	const register = (node: HTMLElement) => {
		const input = node.querySelector("input");
		if (!input || !registerItem) return;
		return registerItem(input);
	};
</script>

<div {@attach register} class={className}>
	<Toggle
		bind:checked
		layout="block"
		class="min-h-8 flex-row-reverse rounded-[calc(var(--radius-md)-var(--spacing))] px-xs typography-paragraph-regular hover:bg-background-inset"
	>
		<span class="flex items-center gap-1.5 whitespace-nowrap">
			{#if Icon}
				<Icon class="size-3.5 shrink-0" aria-hidden="true" />
			{/if}
			{@render children()}
		</span>
	</Toggle>
</div>
