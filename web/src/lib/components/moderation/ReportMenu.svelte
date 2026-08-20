<script lang="ts">
	import { page } from "$app/state";
	import Ellipsis from "$icon/ellipsis";
	import Flag from "$icon/flag";
	import UserX from "$icon/user-x";
	import type { ReportSubject } from "$lib/api/moderation";
	import { getAuth } from "$lib/auth.svelte";
	import Dropdown from "$lib/components/ui/Dropdown.svelte";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import { tick } from "svelte";
	import ReportDialog from "./ReportDialog.svelte";

	interface Props {
		subjectUri: string;
		subjectCid?: string;
		subjectNoun?: string;
		authorDid: string;
		authorHandle: string;
		labelerDid?: string;
		group?: string;
	}

	let {
		subjectUri,
		subjectCid,
		subjectNoun = "comment",
		authorDid,
		authorHandle,
		labelerDid,
		group
	}: Props = $props();

	const auth = getAuth();
	const labeler = $derived(
		labelerDid ?? (page.data.publicConfig?.moderationServiceDid as string | undefined) ?? ""
	);
	const visible = $derived(
		Boolean(labeler) && Boolean(auth?.currentDid) && !auth.hasAccount(authorDid)
	);

	let open = $state(false);
	let subject = $state<ReportSubject | null>(null);
	let subjectLabel = $state("");

	const openWith = async (next: ReportSubject, label: string) => {
		subject = next;
		subjectLabel = label;
		await tick();
		open = true;
	};
</script>

{#if visible}
	<Dropdown
		{group}
		align="right"
		label="More actions"
		menuClass="w-48"
		class="text-foreground-subtle hover:text-foreground-default"
	>
		{#snippet trigger()}
			<Ellipsis class="size-3" />
		{/snippet}
		{#if subjectCid}
			<DropdownItem
				icon={Flag}
				size="small"
				onclick={() =>
					openWith(
						{ kind: "record", uri: subjectUri, cid: subjectCid },
						`this ${subjectNoun}`
					)}
			>
				Report {subjectNoun}
			</DropdownItem>
		{/if}
		<DropdownItem
			icon={UserX}
			size="small"
			onclick={() => openWith({ kind: "account", did: authorDid }, `@${authorHandle}`)}
		>
			Report user
		</DropdownItem>
	</Dropdown>

	{#if subject}
		<ReportDialog bind:open {subject} {subjectLabel} labelerDid={labeler} />
	{/if}
{/if}
