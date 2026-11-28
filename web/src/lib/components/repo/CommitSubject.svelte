<script lang="ts">
	import type { Attachment } from "svelte/attachments";
	import type { ResolvedPathname } from "$app/types";
	import CommitBodyToggle from "#lib/components/repo/CommitBodyToggle.svelte";

	interface Props {
		href: ResolvedPathname;
		subject: string;
		hasBody: boolean;
		signOffOnly?: boolean;
		expanded: boolean;
		ontoggle: () => void;
	}

	let { href, subject, hasBody, signOffOnly = false, expanded, ontoggle }: Props = $props();

	const lead = $derived(subject.slice(0, subject.lastIndexOf(" ") + 1));
	const last = $derived(subject.slice(lead.length));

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
	class="tngl-commit-subject group/subject relative line-clamp-2 wrap-break-word data-truncated:pr-8"
	{@attach hasBody ? markTruncation : undefined}
>
	{#if hasBody}
		<a {href} class="text-foreground-default no-underline group-has-[a:hover]/subject:underline"
			>{lead}<span class="sr-only">{last}</span></a
		><span class="whitespace-nowrap"
			><a
				{href}
				tabindex="-1"
				aria-hidden="true"
				class="text-foreground-default no-underline group-has-[a:hover]/subject:underline"
				>{last}</a
			>
			<CommitBodyToggle
				{expanded}
				{signOffOnly}
				onclick={ontoggle}
				class="ml-1 align-top in-data-truncated:absolute in-data-truncated:right-0 in-data-truncated:bottom-0 in-data-truncated:ml-0"
			/></span
		>
	{:else}
		<a {href} class="text-foreground-default no-underline hover:underline">{subject}</a>
	{/if}
</div>
