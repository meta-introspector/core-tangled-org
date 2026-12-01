<script lang="ts">
	import TriangleAlert from "$icon/triangle-alert";
	import MessageSquareWarning from "$icon/message-square-warning";
	import UserX from "$icon/user-x";
	import type { ReportSubject } from "#lib/api/moderation.ts";
	import Separator from "#lib/components/ui/Separator.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import { tick } from "svelte";
	import ReportDialog from "#lib/components/moderation/ReportDialog.svelte";
	import { createReporting } from "#lib/components/moderation/reporting.svelte.ts";

	type SubjectNoun = "comment" | "reply" | "issue" | "pull request";

	interface Props {
		authorDid: string;
		authorHandle: string;
		subjectUri?: string;
		subjectCid?: string;
		subjectPrivate?: boolean;
		separate?: boolean;
		subjectNoun?: SubjectNoun;
		labelerDid?: string;
	}

	let {
		authorDid,
		authorHandle,
		subjectUri,
		subjectCid,
		subjectPrivate,
		separate = false,
		subjectNoun = "comment",
		labelerDid
	}: Props = $props();

	const reporting = createReporting(() => labelerDid);
	const record = $derived<ReportSubject | null>(
		subjectUri && subjectCid
			? { kind: "record", uri: subjectUri, cid: subjectCid, private: subjectPrivate }
			: null
	);

	let open = $state(false);
	let subject = $state<ReportSubject | null>(null);
	let subjectLabel = $state("");

	const icon = $derived.by(() => {
		switch (subjectNoun) {
			case "issue":
			case "pull request":
				return TriangleAlert;
			case "comment":
			case "reply":
				return MessageSquareWarning;
		}
	});

	const openWith = async (next: ReportSubject, label: string) => {
		subject = next;
		subjectLabel = label;
		await tick();
		open = true;
	};
</script>

{#if (subjectPrivate === false || (subjectPrivate === undefined && !subjectUri)) && reporting.canReport(authorDid)}
	{#if separate}<Separator />{/if}
	{#if record}
		<DropdownItem {icon} onclick={() => openWith(record, `this ${subjectNoun}`)} danger={true}>
			Report {subjectNoun}
		</DropdownItem>
	{/if}
	<DropdownItem
		icon={UserX}
		onclick={() => openWith({ kind: "account", did: authorDid }, `@${authorHandle}`)}
		danger={true}
	>
		Report user
	</DropdownItem>

	{#if subject}
		<ReportDialog bind:open {subject} {subjectLabel} labelerDid={reporting.labelerDid} />
	{/if}
{/if}
