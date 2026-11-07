<script lang="ts">
	import { getContext } from "svelte";
	import Check from "$icon/check";
	import Copy from "$icon/copy";
	import X from "$icon/x";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import { createCopy } from "#lib/copy.svelte.ts";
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
	let closing: ReturnType<typeof setTimeout> | undefined;

	$effect(() => () => {
		clipboard.stop();
		clearTimeout(closing);
	});

	const icon = $derived(
		clipboard.status === "copied" ? Check : clipboard.status === "error" ? X : Copy
	);

	// a phone confirms with a toast, so the menu closes at once; on a desktop the item
	// shows the result, with focus still on it, before the menu closes
	const copy = async () => {
		if (mobile.current) close?.();
		await clipboard.copy(value);
		if (!mobile.current) closing = setTimeout(() => close?.(), 900);
	};
</script>

<DropdownItem data-testid="copyMenuItem" {icon} closeOnClick={false} onclick={() => void copy()}>
	{clipboard.status === "copied"
		? "Copied"
		: clipboard.status === "error"
			? "Couldn't copy"
			: label}
	<span role="status" aria-live="polite" class="sr-only">
		{clipboard.status === "copied"
			? "Copied"
			: clipboard.status === "error"
				? "Couldn't copy"
				: ""}
	</span>
</DropdownItem>
