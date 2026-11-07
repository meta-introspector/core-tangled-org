<script lang="ts">
	import Book from "$icon/book";
	import Button from "#lib/components/ui/Button.svelte";
	import type { ExternalHref } from "#lib/safeHref.ts";

	interface Props {
		href: ExternalHref;
		label?: string;
	}

	let { href, label = "Documentation" }: Props = $props();
</script>

<Button {href} icon={Book}>{label}</Button>
