<script lang="ts">
	import type { Snippet } from "svelte";
	import Pencil from "$icon/pencil";
	import Trash2 from "$icon/trash-2";
	import Globe from "$icon/globe";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import MoreMenu from "#lib/components/ui/MoreMenu.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import ReportItems from "#lib/components/moderation/ReportItems.svelte";
	import { createReporting } from "#lib/components/moderation/reporting.svelte.ts";
	import type { ButtonVariants } from "#lib/components/ui/Button.svelte";

	interface Props {
		subject: { uri: string; cid: string; author: { did: string; handle?: string } };
		isPull: boolean;
		canEdit?: boolean;
		editing?: boolean;
		onedit?: () => void;
		canDelete?: boolean;
		deleting?: boolean;
		ondelete?: () => void;
		size?: ButtonVariants["size"];
		menuItems?: Snippet;
	}

	let {
		subject,
		isPull,
		canEdit = false,
		editing = false,
		onedit,
		canDelete = false,
		deleting = false,
		ondelete,
		size,
		menuItems
	}: Props = $props();

	const reporting = createReporting();
</script>

<MoreMenu
	menuClass="w-max min-w-56"
	{size}
	label={isPull ? "More actions for this pull request" : "More actions for this issue"}
>
	{#if canEdit && !editing}
		<DropdownItem icon={Pencil} aria-label="Edit" onclick={onedit}>Edit</DropdownItem>
		<Separator />
	{/if}
	{#if menuItems}
		{@render menuItems()}
	{/if}
	<DropdownItem icon={Globe} onclick={() => navigator.clipboard.writeText(subject.uri)}>
		Copy AT URI
	</DropdownItem>
	{#if reporting.canReport(subject.author.did)}
		<Separator />
	{/if}
	<ReportItems
		subjectUri={subject.uri}
		subjectCid={subject.cid}
		subjectNoun={isPull ? "pull request" : "issue"}
		authorDid={subject.author.did}
		authorHandle={subject.author.handle ?? subject.author.did}
	/>
	{#if canDelete}
		<Separator />
		<DropdownItem
			icon={Trash2}
			danger={true}
			aria-label="Delete"
			disabled={deleting}
			onclick={ondelete}
		>
			Delete
		</DropdownItem>
	{/if}
</MoreMenu>
