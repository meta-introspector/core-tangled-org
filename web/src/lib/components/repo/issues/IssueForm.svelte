<script lang="ts">
	import { untrack } from "svelte";
	import { now as tidNow } from "@atcute/tid";
	import type { Did } from "@atcute/lexicons/syntax";
	import CirclePlus from "$icon/circle-plus";
	import Pencil from "$icon/pencil";
	import X from "$icon/x";
	import { page } from "$app/state";
	import { putIssue } from "$lib/api/issue";
	import { awaitIndexedOrSaved } from "$lib/api/awaitRecord";
	import { createBobbinClient } from "$lib/api/client";
	import { pingIndexNow } from "$lib/api/indexnow";
	import { createEntitySubscription } from "$lib/api/graph";
	import { getAuth } from "$lib/auth.svelte";
	import AccountSelector from "$lib/components/auth/AccountSelector.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import Input from "$lib/components/ui/Input.svelte";
	import MarkdownEditor from "$lib/components/ui/MarkdownEditor.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import { type MarkupContext } from "$lib/markup";
	import { createAction } from "$lib/action.svelte";
	import type { IssueRecord } from "$lib/api/issue";
	import type { RecordView } from "$lib/api/records";

	interface Props {
		repoDid: string;
		markup: MarkupContext;
		mode?: "create" | "edit";
		authorDid?: string;
		bobbinUrl?: string;
		rkey?: string;
		createdAt?: string;
		title?: string;
		body?: string;
		submitLabel?: string;
		bodyPlaceholder?: string;
		submit?: (input: { title: string; body: string }) => Promise<void>;
		onsaved?: (saved: RecordView<IssueRecord>) => void;
		oncancel: () => void;
	}

	let {
		repoDid,
		markup,
		mode = "create",
		authorDid,
		bobbinUrl: propBobbinUrl,
		rkey,
		createdAt,
		title: initialTitle = "",
		body: initialBody = "",
		submitLabel,
		bodyPlaceholder = "Describe your issue. Markdown is supported.",
		submit,
		onsaved,
		oncancel
	}: Props = $props();

	const auth = getAuth();
	const bobbinUrl = $derived(
		propBobbinUrl ?? (page.data.publicConfig?.bobbinUrl as string | undefined)
	);
	const accounts = $derived(auth?.accounts ?? []);

	let picked = $state<string | null>(null);
	const actingDid = $derived(
		accounts.find((account) => account.did === picked)?.did ??
			authorDid ??
			auth?.currentDid ??
			""
	);

	let title = $state(untrack(() => initialTitle));
	let body = $state(untrack(() => initialBody));
	const submitText = $derived(submitLabel ?? (mode === "edit" ? "Save" : "Create issue"));
	const submitIcon = $derived(mode === "edit" ? Pencil : CirclePlus);

	const save = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		if (!auth?.currentDid || title.trim() === "") return;
		if (submit) {
			await submit({ title, body });
			return;
		}
		const agent = await auth.agentFor(actingDid as Did);
		const targetRkey = rkey ?? tidNow();
		const record: IssueRecord = {
			$type: "sh.tangled.repo.issue",
			repo: repoDid as IssueRecord["repo"],
			title,
			body,
			createdAt: createdAt ?? new Date().toISOString()
		};
		const saved = await putIssue(agent, targetRkey, record);
		if (bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		// auto-subscribe the creator to notifications on this issue (create only)
		if (mode === "create") {
			const entityUri = `at://${actingDid}/sh.tangled.repo.issue/${targetRkey}`;
			createEntitySubscription(agent, entityUri).catch((err) => {
				console.error("Failed to auto-subscribe to issue:", err);
			});

			if (typeof window !== "undefined") {
				const issuePath = window.location.pathname.replace(/\/new\/?$/, `/${targetRkey}`);
				pingIndexNow(`https://tangled.org${issuePath}`);
			}
		}
		onsaved?.(saved);
	});
	const canSubmit = $derived(title.trim() !== "" && !save.loading);
</script>

<form onsubmit={save.run} class="flex flex-col gap-4">
	<div class="flex flex-col gap-1.5">
		<label for="issue-title" class="typography-paragraph-small text-foreground-default"
			>Title</label
		>
		<Input id="issue-title" name="title" required bind:value={title} disabled={save.loading} />
	</div>

	<div class="flex flex-col gap-1.5">
		<span class="typography-paragraph-small text-foreground-default">Body</span>

		<MarkdownEditor
			id="issue-body"
			name="body"
			rows={12}
			placeholder={bodyPlaceholder}
			{markup}
			bind:value={body}
			disabled={save.loading}
		/>
	</div>

	<ErrorAlert label={save.error} />

	<div class="flex items-center justify-end gap-2">
		{#if mode === "create"}
			<AccountSelector
				{accounts}
				bind:value={() => actingDid, (did) => (picked = did)}
				label="Open as"
				disabled={save.loading}
				group="issue-form"
				class="mr-auto"
			/>
		{/if}
		<Button type="button" variant="default" icon={X} disabled={save.loading} onclick={oncancel}>
			Cancel
		</Button>
		<Button
			type="submit"
			variant="primary"
			icon={save.loading ? Spinner : submitIcon}
			disabled={!canSubmit}
		>
			{submitText}
		</Button>
	</div>
</form>
