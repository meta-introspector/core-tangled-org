<script lang="ts">
	import { getContext } from "svelte";
	import Check from "$icon/check";
	import Copy from "$icon/copy";
	import X from "$icon/x";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import { createCopy, type CopyStatus } from "#lib/copy.svelte.ts";
	import { mobile } from "#lib/mobile.svelte.ts";

	interface Props {
		// a function gets called on click, not when the menu renders
		value: string | (() => string);
		// names the value: "Copy SHA", never a bare "Copy"
		label: string;
	}

	let { value, label }: Props = $props();

	const close = getContext<(() => void) | undefined>("dropdown-close");
	const clipboard = createCopy(() => ({ label }));

	$effect(() => clipboard.stop);

	const icon = $derived(
		clipboard.status === "copied" ? Check : clipboard.status === "error" ? X : Copy
	);
	const labels = $derived<[CopyStatus, string][]>([
		["idle", label],
		["copied", "Copied"],
		["error", "Couldn't copy"]
	]);

	// a phone confirms with a toast, so the menu closes at once; on a desktop the item
	// shows the result in place and the menu stays open for another action
	const copy = async () => {
		if (mobile.current) close?.();
		await clipboard.copy(value);
	};
</script>

<DropdownItem data-testid="copyMenuItem" {icon} closeOnClick={false} onclick={() => void copy()}>
	<!-- every label shares one grid cell, so the widest sets the item's width and the
	     menu keeps its size while the result shows -->
	<span class="grid">
		{#each labels as [status, text] (status)}
			<span class={["col-start-1 row-start-1", status !== clipboard.status && "invisible"]}
				>{text}</span
			>
		{/each}
	</span>
	<span role="status" aria-live="polite" class="sr-only">
		{clipboard.status === "copied"
			? "Copied"
			: clipboard.status === "error"
				? "Couldn't copy"
				: ""}
	</span>
</DropdownItem>
