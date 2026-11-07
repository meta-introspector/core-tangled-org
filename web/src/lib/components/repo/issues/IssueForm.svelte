<script lang="ts">
	import { untrack } from "svelte";
	import type { Did } from "@atcute/lexicons/syntax";
	import CirclePlus from "$icon/circle-plus";
	import Pencil from "$icon/pencil";
	import X from "$icon/x";
	import { page } from "$app/state";
	import type { ResolvedPathname } from "$app/types";
	import { createTicket, editTicket } from "#lib/api/ticket.ts";
	import { knotFor } from "#lib/api/repo.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import { cobRefOf, type CobRecord } from "#lib/api/cob.ts";
	import { uploadPending, type PendingImage } from "#lib/api/markupBlobs.ts";
	import { rkeyFromUri } from "#lib/api/uri.ts";
	import { awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { pingIndexNow } from "#lib/api/indexnow.ts";
	import { createEntitySubscription } from "#lib/api/graph.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import AccountSelector from "#lib/components/auth/AccountSelector.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import StaleReload from "#lib/components/ui/StaleReload.svelte";
	import Field from "#lib/components/ui/Field.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import MarkdownEditor from "#lib/components/ui/MarkdownEditor.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import { type MarkupContext } from "#lib/markup/index.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import type { RecordView, TicketRecord } from "#lib/api/records.ts";

	interface Props {
		repoDid: string;
		knot: string;
		markup: MarkupContext;
		mode?: "create" | "edit";
		authorDid?: string;
		bobbinUrl?: string;
		uri?: string;
		cid?: string;
		title?: string;
		body?: string;
		submitLabel?: string;
		bodyPlaceholder?: string;
		submit?: (input: { title: string; body: string }) => Promise<void>;
		onsaved?: (saved: RecordView<TicketRecord>) => void;
		oncancel?: () => void;
		/** where Cancel goes when leaving the form is a navigation, not a local close */
		cancelHref?: ResolvedPathname;
	}

	let {
		repoDid,
		knot,
		markup,
		mode = "create",
		authorDid,
		bobbinUrl: propBobbinUrl,
		uri,
		cid,
		title: initialTitle = "",
		body: initialBody = "",
		submitLabel,
		bodyPlaceholder = "Describe your issue. Markdown is supported.",
		submit,
		onsaved,
		oncancel,
		cancelHref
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
	let pending = $state<PendingImage[]>([]);
	const submitText = $derived(submitLabel ?? (mode === "edit" ? "Save" : "Create issue"));
	const submitIcon = $derived(mode === "edit" ? Pencil : CirclePlus);

	// the knot can save the issue while bobbin times out, so a retry edits instead of creating
	let created: { saved: CobRecord<TicketRecord>; title: string; body: string } | undefined;
	const save = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		if (!auth?.currentDid || title.trim() === "") return;
		if (submit) {
			await submit({ title, body });
			return;
		}
		const agent = await auth.agentFor(actingDid as Did);
		const knotOrigin = knotFor(knot);
		const editing = uri ? cobRefOf({ uri, cid }) : created?.saved;
		const upload = () =>
			uploadPending(
				agent,
				createBobbinClient({ serviceUrl: auth.bobbinUrl }),
				didOf(repoDid),
				pending,
				body
			);
		const saved =
			created && created.title === title && created.body === body
				? created.saved
				: editing
					? await editTicket(agent, knotOrigin, editing, {
							title,
							body,
							blobs: await upload()
						})
					: await createTicket(agent, knotOrigin, didOf(repoDid), {
							title,
							body,
							blobs: await upload()
						});
		if (!uri) created = { saved, title, body };
		if (bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		// auto-subscribe the creator to notifications on this issue (create only)
		if (mode === "create") {
			createEntitySubscription(agent, saved.uri).catch((err) => {
				console.error("Failed to auto-subscribe to issue:", err);
			});

			if (typeof window !== "undefined") {
				const issuePath = window.location.pathname.replace(
					/\/new\/?$/,
					`/${rkeyFromUri(saved.uri)}`
				);
				pingIndexNow(`https://tangled.org${issuePath}`);
			}
		}
		onsaved?.(saved);
	});
	const canSubmit = $derived(title.trim() !== "" && !save.loading);
</script>

<form onsubmit={save.run} class="flex flex-col gap-md">
	<Field label="Title" for="issue-title" required>
		<Input
			id="issue-title"
			name="title"
			required
			placeholder="One-line summary of your issue."
			bind:value={title}
			disabled={save.loading}
		/>
	</Field>

	<Field label="Body" for="issue-body">
		<MarkdownEditor
			id="issue-body"
			name="body"
			rows={12}
			placeholder={bodyPlaceholder}
			{markup}
			bind:value={body}
			owner={repoDid}
			bind:pending
			disabled={save.loading}
		/>
	</Field>

	<ErrorAlert label={save.error} />
	<StaleReload cause={save.cause} />

	<div class="flex items-center justify-end gap-xs">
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
		{#if cancelHref}
			<Button href={cancelHref} variant="default" icon={X} disabled={save.loading}
				>Cancel</Button
			>
		{:else if oncancel}
			<Button
				type="button"
				variant="default"
				icon={X}
				disabled={save.loading}
				onclick={oncancel}
			>
				Cancel
			</Button>
		{/if}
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
