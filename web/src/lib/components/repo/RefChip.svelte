<script module lang="ts">
	import { tv } from "tailwind-variants";

	export const refChip = tv({
		base: "flex w-fit max-w-full min-w-0 items-center justify-center gap-2xs whitespace-nowrap"
	});
</script>

<script lang="ts">
	import { resolve } from "$app/paths";

	interface Props {
		ownerHandle: string;
		repoName: string;
		ref: string;
		class?: string;
	}

	let { ownerHandle, repoName, ref, class: className = "" }: Props = $props();

	const isCommit = $derived(/^[0-9a-f]{7,64}$/.test(ref));
	const label = $derived(isCommit ? ref.slice(0, 8) : ref);
	const description = $derived(isCommit ? `commit ${label}` : label);

	const treeHref = $derived(
		resolve(`/${ownerHandle}/${repoName}/tree/${encodeURIComponent(ref)}` as "/")
	);
</script>

<div class={refChip({ class: className })}>
	<span class="shrink-0 text-foreground-muted">at{isCommit ? " commit" : ""}</span>
	<a
		href={treeHref}
		aria-label="Browse {description}"
		title={ref}
		class="min-w-0 truncate text-foreground-default no-underline hover:underline">{label}</a
	>
</div>
