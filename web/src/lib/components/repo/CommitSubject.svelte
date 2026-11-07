<script lang="ts">
	import type { Attachment } from "svelte/attachments";
	import type { ResolvedPathname } from "$app/types";
	import CommitBodyToggle from "#lib/components/repo/CommitBodyToggle.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";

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
	<RowLink {href}>{subject}</RowLink>
	{#if hasBody}
		<CommitBodyToggle
			{expanded}
			onclick={ontoggle}
			class="ml-1 align-top in-data-truncated:absolute in-data-truncated:right-0 in-data-truncated:bottom-0 in-data-truncated:ml-0"
		/>
	{/if}
</div>
