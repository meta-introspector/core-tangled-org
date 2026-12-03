<script lang="ts">
	import { stringHref } from "#lib/components/strings/urls.ts";
	import CalendarDays from "$icon/calendar-days";
	import SquareText from "$icon/square-text";
	import Info from "$icon/info";
	import Pencil from "$icon/pencil";
	import Trash2 from "$icon/trash-2";
	import Button, { button } from "#lib/components/ui/Button.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import OwnerTitle from "#lib/components/repo/OwnerTitle.svelte";
	import StarButton from "#lib/components/repo/StarButton.svelte";

	interface Props {
		ownerHandle: string;
		ownerDid: string;
		rkey: string;
		filename: string;
		description?: string;
		timeLabel: string;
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
		timeLabel,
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
</script>

{#snippet ownerActions()}
	<div class="flex items-center gap-xs">
		<Button variant="default" size="small" icon={Pencil} onclick={onedit} disabled={deleting}>
			Edit
		</Button>
		<MoreMenu
			label="More actions for {filename}"
			size="small"
			buttonVariant="default"
			disabled={deleting}
		>
			<DropdownItem icon={Trash2} danger onclick={ondelete} disabled={deleting}>
				Delete
			</DropdownItem>
		</MoreMenu>
	</div>
{/snippet}

<div class="relative">
	<div class="flex items-center gap-xs max-sm:min-h-7 max-sm:pe-9">
		<div class="min-w-0">
			<OwnerTitle
				avatarLinkClass="max-sm:w-8"
				{ownerDid}
				{ownerHandle}
				name={filename}
				href={selfHref}
			/>
		</div>
		<div class="flex min-w-7 flex-1 justify-end max-sm:@container/star sm:ms-auto sm:flex-none">
			<StarButton
				subject={{ kind: "string", uri: stringUri, cid: stringCid }}
				initialCount={initialStarCount}
				initialRkey={initialStarRkey}
				count="adaptive"
				size="small"
			/>
		</div>
		{#if isOwner}<div class="hidden sm:block">{@render ownerActions()}</div>{/if}
	</div>
	<details class="sm:hidden">
		<summary
			class={button({
				size: "small",
				variant: "ghost",
				square: true,
				class: "absolute end-0 top-0 touch-manipulation list-none [&::-webkit-details-marker]:hidden"
			})}
			aria-label="String details"
			title="String details"
		>
			<Info class="size-3.5" aria-hidden="true" />
		</summary>
		<div
			class="flex flex-col gap-xs pt-xs pb-xs typography-paragraph-small text-foreground-muted"
		>
			{#if description}
				<p class="grid grid-cols-[2rem_minmax(0,1fr)] gap-xs wrap-anywhere">
					<SquareText
						class="mt-[calc((1lh-0.875rem)/2)] size-3.5 justify-self-center"
						aria-hidden="true"
					/>
					<span>{description}</span>
				</p>
			{/if}
			<p class="grid grid-cols-[2rem_minmax(0,1fr)] items-center gap-xs">
				<CalendarDays class="size-3.5 justify-self-center" aria-hidden="true" />{timeLabel}
			</p>
			{#if isOwner}{@render ownerActions()}{/if}
		</div>
	</details>
	<div class="mt-xs hidden typography-paragraph-small text-foreground-muted sm:block">
		{#if description}
			<p data-testid="stringDescription" class="wrap-anywhere">{description}</p>
		{:else}
			<p class="italic">This string has no description</p>
		{/if}
	</div>
</div>
