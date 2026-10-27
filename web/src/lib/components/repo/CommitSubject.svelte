<script lang="ts">
	import type { Attachment } from "svelte/attachments";
	import type { ResolvedPathname } from "$app/types";
	import CommitBodyToggle from "#lib/components/repo/CommitBodyToggle.svelte";

	interface Props {
		href: ResolvedPathname;
		subject: string;
		hasBody: boolean;
		expanded: boolean;
		ontoggle: () => void;
	}

	let { href, subject, hasBody, expanded, ontoggle }: Props = $props();

	const markTruncation: Attachment<HTMLElement> = (node) => {
		const measure = () => {
			node.removeAttribute("data-truncated");
			node.toggleAttribute("data-truncated", node.scrollHeight > node.clientHeight);
		};
		const observer = new ResizeObserver(measure);
		observer.observe(node, { box: "border-box" });
		return () => observer.disconnect();
	};
</script>

<div
	class="relative line-clamp-2 wrap-break-word data-truncated:pr-8"
	{@attach hasBody ? markTruncation : undefined}
>
	<a {href} class="text-foreground-default no-underline hover:underline">{subject}</a>
	{#if hasBody}
		<CommitBodyToggle
			{expanded}
			onclick={ontoggle}
			class="ml-1 h-5 min-h-5 align-top [--btn-radius:9999px] in-data-truncated:absolute in-data-truncated:right-0 in-data-truncated:bottom-0 in-data-truncated:ml-0"
		/>
	{/if}
</div>
