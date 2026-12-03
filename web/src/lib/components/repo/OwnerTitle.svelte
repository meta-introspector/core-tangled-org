<script lang="ts">
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
	import type { Snippet } from "svelte";
	import Avatar from "#lib/components/ui/Avatar.svelte";

	interface Props {
		ownerDid: string;
		ownerHandle: string;
		name: string;
		href: ResolvedPathname;
		avatarLinkClass?: string;
		badge?: Snippet;
		children?: Snippet;
	}

	let { ownerDid, ownerHandle, name, href, avatarLinkClass, badge, children }: Props = $props();

	const profileHref = $derived(resolve(`/${ownerHandle}` as "/"));
</script>

<div class="flex w-full items-center gap-xs typography-paragraph-large font-normal">
	<a
		href={profileHref}
		aria-label={ownerHandle}
		class={["flex shrink-0 justify-center", avatarLinkClass]}
	>
		<Avatar did={ownerDid} handle={ownerHandle} size="large" />
	</a>
	<div class="flex h-lh min-w-0 flex-row-reverse flex-wrap justify-end gap-x-xs overflow-hidden">
		{#if badge}
			<span class="flex shrink-0 items-center">{@render badge()}</span>
		{/if}
		<a
			{href}
			title={name}
			class="min-w-0 truncate font-bold text-foreground-default no-underline hover:underline"
		>
			{name}
		</a>
		<span class="flex gap-xs">
			<a
				href={profileHref}
				tabindex="-1"
				aria-hidden="true"
				class="text-foreground-default no-underline hover:underline"
			>
				{ownerHandle}
			</a>
			<span class="text-foreground-subtle select-none" aria-hidden="true">/</span>
		</span>
	</div>
	{@render children?.()}
</div>
