<script lang="ts">
	import { resolve } from "$app/paths";
	import Shield from "$icon/shield";
	import AvatarList from "#lib/components/profile/AvatarList.svelte";
	import type { NetworkVouch } from "#lib/components/profile/types.ts";
	import Link from "#lib/components/ui/Link.svelte";
	import { plural } from "#lib/format.ts";

	interface Props {
		// handle of the profile these vouches are about
		subjectHandle: string;
		vouches: NetworkVouch[];
		// forwarded to the avatar lists; off inside a hovercard to avoid nesting
		popover?: boolean;
	}

	let { subjectHandle, vouches, popover = true }: Props = $props();

	const vouchers = $derived(vouches.filter((v) => v.kind === "vouch"));
	const denouncers = $derived(vouches.filter((v) => v.kind === "denounce"));
	const href = $derived(resolve(`/${subjectHandle}?tab=vouches` as "/"));

	const both = $derived(vouchers.length > 0 && denouncers.length > 0);
	const vouchBorder = $derived(
		both
			? "rounded-t-md border-x border-t border-green-600/25 dark:border-green-400/25"
			: "rounded-md border border-green-600/25 dark:border-green-400/25"
	);
	const denounceBorder = $derived(
		both
			? "rounded-b-md border-x border-b border-red-600/25 dark:border-red-400/25"
			: "rounded-md border border-red-600/25 dark:border-red-400/25"
	);
</script>

{#if vouchers.length > 0 || denouncers.length > 0}
	<div>
		{#if vouchers.length > 0}
			<div
				class="flex items-center justify-between gap-sm bg-green-100 p-xs text-green-800 dark:bg-green-900 dark:text-green-200 {vouchBorder}"
			>
				<span
					class="inline-flex gap-2xs typography-paragraph-small text-green-800 dark:text-green-200"
				>
					<Shield />
					<Link class="text-green-800 dark:text-green-200" {href}>
						Vouched for by {vouchers.length}
						{plural(vouchers.length, "user", "users")}
					</Link></span
				>
				<AvatarList people={vouchers} {popover} />
			</div>
		{/if}

		{#if denouncers.length > 0}
			<div
				class="flex items-center justify-between gap-sm bg-red-100 p-xs text-red-800 dark:bg-red-900 dark:text-red-200 {denounceBorder}"
			>
				<a
					{href}
					class="typography-paragraph-regular text-red-800 hover:no-underline dark:text-red-200"
				>
					Denounced by {denouncers.length}
					{plural(denouncers.length, "user", "users")}
				</a>
				<AvatarList people={denouncers} {popover} />
			</div>
		{/if}
	</div>
{/if}
