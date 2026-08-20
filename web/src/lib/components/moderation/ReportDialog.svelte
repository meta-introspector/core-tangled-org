<script lang="ts">
	import Check from "$icon/check";
	import Flag from "$icon/flag";
	import X from "$icon/x";
	import { createAction } from "$lib/action.svelte";
	import { createReport, reportErrorMessage, type ReportSubject } from "$lib/api/moderation";
	import { getAuth } from "$lib/auth.svelte";
	import type { Did } from "@atcute/lexicons/syntax";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Field from "$lib/components/ui/Field.svelte";
	import Modal from "$lib/components/ui/Modal.svelte";
	import Select from "$lib/components/ui/Select.svelte";
	import Textarea from "$lib/components/ui/Textarea.svelte";
	import { REPORT_REASONS } from "./reportReasons";

	interface Props {
		open?: boolean;
		subject: ReportSubject;
		subjectLabel: string;
		labelerDid: string;
		reporterDid?: string;
	}

	let {
		open = $bindable(false),
		subject,
		subjectLabel,
		labelerDid,
		reporterDid
	}: Props = $props();

	const auth = getAuth();

	let reasonType = $state("");
	let details = $state("");
	let sent = $state(false);

	$effect(() => {
		if (!open) return;
		reasonType = "";
		details = "";
		sent = false;
	});

	const submit = createAction(async () => {
		const did = reporterDid ?? auth.currentDid;
		if (!did || !reasonType) return;
		const agent = await auth.agentFor(did as Did);
		await createReport(agent, labelerDid, { subject, reasonType, reason: details });
		sent = true;
	}, reportErrorMessage);
</script>

<Modal
	bind:open
	title={sent ? "Report sent" : `Report ${subjectLabel}`}
	description={sent
		? "The moderation team will take it from here. Thanks for flagging it."
		: "Reports go to Tangled's moderation service. They are not shared with the person you are reporting."}
>
	{#if !sent}
		<Field label="Reason" required>
			{#snippet children({ id })}
				<Select
					{id}
					options={REPORT_REASONS}
					bind:value={reasonType}
					placeholder="Pick a reason"
					disabled={submit.loading}
				/>
			{/snippet}
		</Field>

		<Field label="Details" subtitle="Optional, but it helps.">
			{#snippet children({ id })}
				<Textarea
					{id}
					bind:value={details}
					size="small"
					resizeable
					maxlength={2000}
					placeholder="Anything the moderators should know?"
					disabled={submit.loading}
				/>
			{/snippet}
		</Field>

		<ErrorAlert label={submit.error} />
	{/if}

	{#snippet footer()}
		{#if sent}
			<Button
				variant="default"
				class="flex-1 gap-2"
				icon={Check}
				onclick={() => (open = false)}
			>
				Done
			</Button>
		{:else}
			<Button
				variant="default"
				class="flex-1 gap-2"
				icon={X}
				disabled={submit.loading}
				onclick={() => (open = false)}
			>
				Cancel
			</Button>
			<Button
				variant="danger"
				class="flex-1 gap-2"
				icon={Flag}
				loading={submit.loading}
				disabled={!reasonType}
				onclick={() => submit.run()}
			>
				Report
			</Button>
		{/if}
	{/snippet}
</Modal>
