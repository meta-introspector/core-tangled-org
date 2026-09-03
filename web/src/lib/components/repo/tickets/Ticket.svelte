<script lang="ts">
	import Pencil from "$icon/pencil";
	import Trash2 from "$icon/trash-2";
	import Button from "$lib/components/ui/Button.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import ReportItems from "$lib/components/moderation/ReportItems.svelte";
	import { createReporting } from "$lib/components/moderation/reporting.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import TicketBody from "$lib/components/repo/tickets/TicketBody.svelte";
	import TicketForm from "$lib/components/repo/tickets/TicketForm.svelte";
	import TicketInfoBar from "$lib/components/repo/tickets/TicketInfoBar.svelte";
	import { createAction } from "$lib/action.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import type { MarkupContext } from "$lib/markup";
	import type { Snippet } from "svelte";
	import Reactions from "$lib/components/reaction/Reactions.svelte";
	import type { ReactionGroup } from "$lib/components/reaction/reactions";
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
		reactions?: ReactionGroup[];
		reactionsAlwaysShow?: boolean;
		onedit?: (input: { title: string; body: string; targetBranch?: string }) => Promise<void>;
		ondelete?: () => Promise<void>;
		// rendered after the built-in edit/delete pair, for actions that are not acl-gated
		extraActions?: Snippet;
		extraInfo?: Snippet;
	}

	let {
		ticket,
		markup,
		reactions = [],
		reactionsAlwaysShow = false,
		onedit,
		ondelete,
		extraActions,
		extraInfo
	}: Props = $props();

	const auth = getAuth();
	const reporting = createReporting();
	const isAuthor = $derived(auth.currentDid === ticket.author.did);
	const isPull = $derived(ticket.targetBranch !== undefined);
	const showActionRow = $derived(
		reactions.length > 0 ||
			(reactionsAlwaysShow && auth.currentUser !== null) ||
			reporting.canReport(ticket.author.did)
	);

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
	<div class="flex flex-col gap-6">
		<header class="flex flex-col gap-3">
			<div class="flex flex-wrap items-center gap-2">
				<h1 class="flex-1 typography-paragraph-large">
					<span class="font-medium">{ticket.title}</span>
					<span class="typography-monospace-large text-foreground-muted"
						>#{ticket.rkey}</span
					>
				</h1>
				<div class="ml-auto flex items-center gap-2 self-start">
					{#if isAuthor && onedit}
						<Button
							variant="ghost"
							icon={Pencil}
							aria-label="Edit"
							onclick={() => (editing = true)}
						>
							<span class="hidden md:inline">Edit</span>
						</Button>
					{/if}
					{#if isAuthor && ondelete}
						<Button
							variant="ghost"
							icon={remove.loading ? Spinner : Trash2}
							aria-label="Delete"
							disabled={remove.loading}
							onclick={remove.run}
						>
							<span class="hidden md:inline">Delete</span>
						</Button>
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
				openedBy
				{extraInfo}
			/>
		</header>
		<div class="flex flex-col gap-4">
			<TicketBody body={ticket.body} bodyHtml={ticket.bodyHtml} />
			{#if showActionRow}
				<div class="flex items-center gap-2">
					<Reactions
						{reactions}
						subjectUri={ticket.uri}
						alwaysShow={reactionsAlwaysShow}
					/>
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
			{/if}
		</div>
		<ErrorAlert label={remove.error} />
	</div>
{/if}
