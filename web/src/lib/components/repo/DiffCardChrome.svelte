<script module lang="ts">
	export type DiffCardStickyTop = "commit" | "page" | "viewport";

	const stickyTopClasses: Record<DiffCardStickyTop, string> = {
		commit: "top-[calc(3rem+env(safe-area-inset-top))] z-5",
		page: "top-24.5 z-10",
		viewport: "top-14 z-10"
	};
</script>

<script lang="ts">
	import ChevronDown from "$icon/chevron-down";
	import ChevronRight from "$icon/chevron-right";
	import type { Snippet } from "svelte";

	interface Props {
		id: string;
		open?: boolean;
		stickyTop?: DiffCardStickyTop;
		header: Snippet;
		actions?: Snippet;
		body: Snippet;
	}

	let {
		id,
		open = $bindable(true),
		stickyTop = "commit",
		header,
		actions,
		body
	}: Props = $props();
</script>

<details bind:open {id} class="mx-auto w-full bg-background-default">
	<summary
		class={[
			"sticky cursor-pointer list-none bg-background-default",
			stickyTopClasses[stickyTop]
		]}
	>
		<div
			class={[
				"flex justify-between border border-border-default transition-colors duration-150 hover:bg-background-subtle",
				open ? "rounded-t-sm" : "rounded-sm"
			]}
		>
			<div class="flex items-center gap-2 overflow-x-auto px-2.5 py-2 select-none">
				{#if open}
					<ChevronDown class="size-3.5 shrink-0" aria-hidden="true" />
				{:else}
					<ChevronRight class="size-3.5 shrink-0" aria-hidden="true" />
				{/if}
				{@render header()}
			</div>
			{#if actions}
				<div class="flex items-center pr-1">
					{@render actions()}
				</div>
			{/if}
		</div>
	</summary>

	<div class="overflow-clip rounded-b-sm border-x border-b border-border-default">
		{@render body()}
	</div>
</details>
