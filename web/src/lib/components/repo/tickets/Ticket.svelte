<script lang="ts">
	import Pencil from "$icon/pencil";
	import Trash2 from "$icon/trash-2";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import ReportItems from "$lib/components/moderation/ReportItems.svelte";
	import { createReporting } from "$lib/components/moderation/reporting.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import TicketBody from "./TicketBody.svelte";
	import TicketForm from "./TicketForm.svelte";
	import TicketInfoBar from "./TicketInfoBar.svelte";
	import { createAction } from "$lib/action.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import type { MarkupContext } from "$lib/markup";
	import type { Snippet } from "svelte";
	import Reactions from "$lib/components/reaction/Reactions.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";

	interface Props {
		// ticketView
		ticket: {
			uri: string;
			cid: string;
			rkey: string;
			title: string;
			body: string;
			bodyHtml: string | null;
			state: "open" | "closed" | "merged";
			author: {
				// profileViewBasic
				did: string;
				handle?: string;
			};
			createdAt: string;
			targetBranch?: string;
		};
		markup: MarkupContext;
		onedit?: (input: { title: string; body: string; targetBranch?: string }) => Promise<void>;
		ondelete?: () => Promise<void>;
		// rendered after the built-in edit/delete pair, for actions that are not acl-gated
		extraActions?: Snippet;
		extraInfo?: Snippet;
	}

	let { ticket, markup, onedit, ondelete, extraActions, extraInfo }: Props = $props();

	const auth = getAuth();
	const reporting = createReporting();
	const isAuthor = $derived(auth.currentDid === ticket.author.did);
	const isPull = $derived(ticket.targetBranch !== undefined);

	let editing = $state(false);

	const remove = createAction(async () => {
		if (!ondelete) return;
		if (!confirm("Delete this? This cannot be undone.")) return;
		await ondelete();
	});
</script>

{#if editing && onedit}
	<TicketForm
		{markup}
		mode="edit"
		title={ticket.title}
		body={ticket.body}
		targetBranch={ticket.targetBranch}
		onsubmit={async (input) => {
			await onedit(input);
			editing = false;
		}}
		oncancel={() => (editing = false)}
	/>
{:else}
	<div class="space-y-5">
		<header>
			<div class="mb-2 flex flex-wrap items-center">
				<h1 class="typography-paragraph-large">
					<span class="font-medium">{ticket.title}</span>
					<span class="text-foreground-muted">#{ticket.rkey}</span>
				</h1>
				<div class="ml-auto flex items-center gap-2">
					{#if isAuthor && onedit}
						<Button icon={Pencil} onclick={() => (editing = true)}>Edit</Button>
					{/if}
					{#if isAuthor && ondelete}
						<Button
							icon={remove.loading ? Spinner : Trash2}
							disabled={remove.loading}
							onclick={remove.run}
						>
							Delete
						</Button>
						<Separator orientation="vertical" />
					{/if}
					{#if extraActions}
						<div class="flex items-center gap-2">
							{@render extraActions()}
						</div>
					{/if}
				</div>
			</div>
			<TicketInfoBar
				{isPull}
				state={ticket.state}
				authorHandle={ticket.author.handle}
				authorDid={ticket.author.did}
				createdAt={ticket.createdAt}
				targetBranch={ticket.targetBranch}
				{extraInfo}
			/>
		</header>
		<div class="space-y-2">
			<TicketBody body={ticket.body} bodyHtml={ticket.bodyHtml} />
			<div class="flex items-center gap-2">
				<Reactions reactions={[]} subjectUri={ticket.uri} />
				{#if reporting.canReport(ticket.author.did)}
					<MoreMenu
						class="ml-auto"
						label={isPull
							? "More actions for this pull request"
							: "More actions for this issue"}
					>
						<ReportItems
							subjectUri={ticket.uri}
							subjectCid={ticket.cid}
							subjectNoun={isPull ? "pull request" : "issue"}
							authorDid={ticket.author.did}
							authorHandle={ticket.author.handle ?? ticket.author.did}
						/>
					</MoreMenu>
				{/if}
			</div>
		</div>
		<ErrorAlert label={remove.error} />
	</div>
{/if}
