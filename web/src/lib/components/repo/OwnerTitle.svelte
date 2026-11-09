<script lang="ts">
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
	import type { Snippet } from "svelte";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Crumb from "#lib/components/ui/Crumb.svelte";

	interface Props {
		ownerDid: string;
		ownerHandle: string;
		name: string;
		href: ResolvedPathname;
		children?: Snippet;
	}

	let { ownerDid, ownerHandle, name, href, children }: Props = $props();

	const profileHref = $derived(resolve(`/${ownerHandle}` as "/"));
</script>

<div class="flex w-full items-center gap-xs typography-paragraph-large font-normal">
	<Crumb href={profileHref} aria-label={ownerHandle} class="mx-0 shrink-0 rounded-full px-0">
		<Avatar did={ownerDid} handle={ownerHandle} size="large" />
	</Crumb>
	<div
		class="mx-[-0.3em] flex h-lh min-w-0 flex-row-reverse flex-wrap justify-end gap-x-xs overflow-hidden px-[0.3em]"
	>
		<Crumb {href} title={name} class="min-w-0 truncate font-bold text-foreground-default">
			{name}
		</Crumb>
		<span class="flex gap-xs">
			<Crumb
				href={profileHref}
				tabindex={-1}
				aria-hidden="true"
				class="text-foreground-default"
			>
				{ownerHandle}
			</Crumb>
			<span class="text-foreground-subtle select-none" aria-hidden="true">/</span>
		</span>
	</div>
	{@render children?.()}
</div>
