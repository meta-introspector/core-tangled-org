<script lang="ts">
	import { resolve } from "$app/paths";
	import { stringHref } from "$lib/components/strings/urls";
	import Pencil from "$icon/pencil";
	import Trash2 from "$icon/trash-2";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import StarButton from "$lib/components/repo/StarButton.svelte";

	interface Props {
		ownerHandle: string;
		ownerDid: string;
		rkey: string;
		filename: string;
		description?: string;
		isOwner?: boolean;
		stringUri: string;
		stringCid?: string;
		initialStarCount?: number | Promise<number>;
		initialStarRkey?: string | null | Promise<string | null>;
		onedit?: () => void;
		ondelete?: () => void;
		deleting?: boolean;
	}

	let {
		ownerHandle,
		ownerDid,
		rkey,
		filename,
		description = "",
		isOwner = false,
		stringUri,
		stringCid,
		initialStarCount,
		initialStarRkey,
		onedit,
		ondelete,
		deleting = false
	}: Props = $props();

	const selfHref = $derived(stringHref(ownerHandle, rkey));
	const profileHref = $derived(resolve(`/${ownerHandle}` as "/"));
</script>

<div class="flex flex-col gap-md sm:flex-row sm:items-start sm:justify-between">
	<div class="flex flex-col gap-xs">
		<div class="flex flex-wrap items-center gap-xs typography-paragraph-regular">
			<a href={profileHref} class="flex items-center gap-xs no-underline hover:underline">
				<Avatar did={ownerDid} handle={ownerHandle} size="regular" />
				<span class="font-medium text-foreground-default">{ownerHandle}</span>
			</a>
			<span class="text-foreground-muted select-none">/</span>
			<a
				href={selfHref}
				class="font-bold text-foreground-default no-underline hover:underline"
			>
				{filename}
			</a>
		</div>

		{#if description}
			<p class="typography-paragraph-small text-foreground-muted">
				{description}
			</p>
		{:else}
			<p class="typography-paragraph-small text-foreground-muted italic">
				This string has no description
			</p>
		{/if}
	</div>

	<div class="flex shrink-0 items-center gap-xs">
		{#if isOwner}
			<Button
				variant="default"
				size="small"
				icon={Pencil}
				onclick={onedit}
				disabled={deleting}
			>
				Edit
			</Button>
			<Button
				variant="destructive"
				size="small"
				icon={Trash2}
				onclick={ondelete}
				disabled={deleting}
			>
				Delete
			</Button>
		{/if}
		<StarButton
			subject={{ kind: "string", uri: stringUri, cid: stringCid }}
			initialCount={initialStarCount}
			initialRkey={initialStarRkey}
		/>
	</div>
</div>
