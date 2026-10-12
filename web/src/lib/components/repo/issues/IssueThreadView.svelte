<script module lang="ts">
	import type { Moderation } from "$lib/api/moderationLabels";
	import type { ReactionGroup } from "$lib/components/reaction/reactions";

	export interface IssueData {
		uri: string;
		cid?: string;
		rkey: string;
		title: string;
		body: string;
		bodyHtml: string | null;
		state: "open" | "closed" | "completed";
		authorDid: string;
		authorHandle: string;
		createdAt: string;
		reactions: ReactionGroup[];
		moderation?: Moderation;
	}
</script>

<script lang="ts">
	import { untrack } from "svelte";
	import { MediaQuery } from "svelte/reactivity";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import BellMinus from "$icon/bell-minus";
	import BellPlus from "$icon/bell-plus";
	import Ban from "$icon/ban";
	import CircleDot from "$icon/circle-dot";
	import { createBobbinClient } from "$lib/api/client";
	import {
		deleteSubscription,
		ensureEntitySubscription,
		getSubscriptionRkey
	} from "$lib/api/graph";
	import { cobRefOf } from "$lib/api/cob";
	import { editTicket, eraseTicket, setTicketState } from "$lib/api/ticket";
	import { knotFor } from "$lib/api/repo";
	import { atUriOf } from "$lib/api/syntax";
	import { createAction } from "$lib/action.svelte";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "$lib/api/awaitRecord";
	import { getAuth } from "$lib/auth.svelte";
	import { getNotifications } from "$lib/notifications.svelte";
	import CommentSection from "$lib/components/comment/CommentSection.svelte";
	import ModerationNotice from "$lib/components/moderation/ModerationNotice.svelte";
	import { createAuthorGate } from "$lib/components/moderation/gate.svelte";
	import type { CommentThread } from "$lib/components/comment/comments";
	import { NO_SUBJECT_LABELS, type SubjectLabels } from "$lib/api/labels";
	import SubjectLabelPanel from "$lib/components/repo/SubjectLabelPanel.svelte";
	import Ticket from "$lib/components/repo/tickets/Ticket.svelte";
	import type { RepoInfo } from "$lib/components/repo/types";
	import Button from "$lib/components/ui/Button.svelte";
	import ConfirmModal from "$lib/components/ui/ConfirmModal.svelte";
	import { mobile } from "$lib/mobile.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import { setMentionPeople, type MentionPerson } from "$lib/components/ui/mentionPeople";
	import { previewMarkup } from "$lib/markup";
	import type { MarkupContext } from "$lib/markup/paths";

	interface Props {
		issue: IssueData;
		comments: CommentThread[];
		markup: MarkupContext;
		repo: RepoInfo;
		bobbinUrl?: string;
		labels?: SubjectLabels;
		canPush?: boolean;
	}

	let props: Props = $props();

	const auth = getAuth();
	const notifications = getNotifications();

	// local state for optimistic replies, re-synced when streamed props land
	let issue = $state<IssueData>(untrack(() => props.issue));
	let comments = $state<CommentThread[]>(untrack(() => props.comments));
	$effect(() => {
		issue = props.issue;
		comments = props.comments;
	});

	const gate = createAuthorGate(
		() => issue.moderation,
		() => issue.authorDid,
		() => issue.uri
	);

	const participants = $derived.by(() => {
		const people: MentionPerson[] = [{ did: issue.authorDid, handle: issue.authorHandle }];
		for (const thread of comments) {
			for (const comment of [thread.self, ...thread.replies]) {
				if (people.some((person) => person.did === comment.authorDid)) continue;
				people.push({ did: comment.authorDid, handle: comment.authorHandle });
			}
		}
		return people;
	});

	setMentionPeople(() => participants);

	const entityUri = $derived(issue.uri);

	$effect(() => {
		void notifications.markEntityVisited(entityUri);
	});

	let subscribed = $state(false);
	let subLoading = $state(true);
	let subToggling = $state(false);
	let subRkey = $state<string | null>(null);
	let subError = $state<string | null>(null);

	$effect(() => {
		const did = auth.currentDid;
		if (!props.bobbinUrl || !did) {
			subscribed = false;
			subRkey = null;
			subLoading = false;
			return;
		}
		let cancelled = false;
		subLoading = true;
		subError = null;
		const ctx = createBobbinClient({ serviceUrl: props.bobbinUrl });
		getSubscriptionRkey(ctx, did, entityUri)
			.then((rkey) => {
				if (cancelled) return;
				subRkey = rkey;
				subscribed = !!rkey;
				subLoading = false;
			})
			.catch(() => {
				if (!cancelled) {
					subLoading = false;
					subError = "Could not load subscription state";
				}
			});
		return () => {
			cancelled = true;
		};
	});

	const toggleSubscription = async () => {
		const agent = auth.agent;
		const did = auth.currentDid;
		if (!agent || !did || !props.bobbinUrl || subLoading || subToggling) return;
		subError = null;
		subToggling = true;
		const ctx = createBobbinClient({ serviceUrl: props.bobbinUrl });
		try {
			if (subscribed && subRkey) {
				await deleteSubscription(agent, subRkey);
				subscribed = false;
				subRkey = null;
			} else {
				subRkey = await ensureEntitySubscription(agent, ctx, did, entityUri);
				subscribed = true;
			}
		} catch {
			subError = "Failed to update subscription";
		} finally {
			subToggling = false;
		}
	};

	const issuesBase = $derived(`/${props.repo.ownerHandle}/${props.repo.name}/issues`);

	const knot = $derived(knotFor(props.repo.knot));

	const narrow = new MediaQuery("width < 40rem");
	const labels = $derived(props.labels ?? NO_SUBJECT_LABELS);
	const hasLabels = $derived(
		labels.definitions.some((definition) => labels.applied[definition.uri]?.length)
	);

	const updateIssue = async ({ title, body }: { title: string; body: string }) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Sign in to edit this issue.");
		const written = await editTicket(agent, knot, atUriOf(issue.uri), { title, body });
		if (props.bobbinUrl) {
			await awaitIndexedOrSaved(createBobbinClient({ serviceUrl: props.bobbinUrl }), written);
		}
		const bodyHtml = body ? await previewMarkup(body, props.markup).catch(() => null) : null;
		issue = { ...issue, cid: written.cid, title, body, bodyHtml };
	};

	const canChangeState = $derived(
		Boolean(auth.currentDid) && (auth.currentDid === issue.authorDid || Boolean(props.canPush))
	);

	const changeState = createAction(async () => {
		const agent = auth.agent;
		if (!agent) return;
		const next = issue.state === "open" ? "closed" : "open";
		const written = await setTicketState(agent, knot, atUriOf(issue.uri), next);
		if (props.bobbinUrl) {
			await awaitIndexedOrSaved(createBobbinClient({ serviceUrl: props.bobbinUrl }), written);
		}
		issue = { ...issue, state: next, cid: written.cid };
	});

	let closeConfirmOpen = $state(false);

	const requestStateChange = () => {
		if (issue.state === "open" && mobile.current) closeConfirmOpen = true;
		else changeState.run();
	};

	const confirmClose = () => {
		closeConfirmOpen = false;
		changeState.run();
	};

	const removeIssue = async () => {
		const agent = auth.agent;
		if (!agent) throw new Error("Sign in to delete this issue.");
		const from = cobRefOf(issue);
		await eraseTicket(agent, knot, from);
		if (props.bobbinUrl) {
			await awaitDeletedRecord(createBobbinClient({ serviceUrl: props.bobbinUrl }), from.uri);
		}
		await goto(resolve(issuesBase as "/"));
	};
</script>

<svelte:head>
	<title
		>{gate.masked ? "Issue" : issue.title} &middot; Issue #{issue.rkey} &middot; {props.repo
			.ownerHandle}/{props.repo.name} &middot; Tangled</title
	>
</svelte:head>

{#snippet labelPanel(direction: "horizontal" | "vertical")}
	<SubjectLabelPanel
		{direction}
		subject={issue.uri}
		repoUri={props.repo.uri}
		knot={props.repo.knot ? knot : undefined}
		{labels}
		listHref={issuesBase}
		settingsHref={`/${props.repo.ownerHandle}/${props.repo.name}/settings#labels`}
		canEdit={props.canPush}
		onwritten={(cid) => (issue = { ...issue, cid })}
	/>
{/snippet}

{#snippet footer()}
	{@render labelPanel("horizontal")}
{/snippet}

<div class="flex flex-col gap-md lg:flex-row lg:items-start">
	<div class="min-w-0 flex-1">
		{#if gate.masked}
			<Card>
				<ModerationNotice {gate} size="regular" />
			</Card>
		{:else}
			<Card class="space-y-lg">
				<Ticket
					ticket={{
						uri: issue.uri,
						cid: issue.cid ?? "",
						rkey: issue.rkey,
						title: issue.title,
						body: issue.body,
						bodyHtml: issue.bodyHtml,
						state: issue.state,
						author: { did: issue.authorDid, handle: issue.authorHandle },
						createdAt: issue.createdAt,
						targetBranch: undefined
					}}
					markup={props.markup}
					knot={props.repo.knot ? knot : undefined}
					reactions={issue.reactions}
					reactionsAlwaysShow
					onedit={updateIssue}
					ondelete={removeIssue}
					footer={narrow.current && (props.canPush || hasLabels) ? footer : undefined}
				>
					{#snippet extraActions()}
						{#if canChangeState}
							<Button
								icon={changeState.loading
									? Spinner
									: issue.state === "open"
										? Ban
										: CircleDot}
								disabled={changeState.loading}
								hideLabelOnMobile
								onclick={requestStateChange}
								data-state={issue.state}
							>
								{issue.state === "open" ? "Close issue" : "Reopen issue"}
							</Button>
							{#if changeState.error}
								<span
									data-testid="stateChangeError"
									role="status"
									class="typography-paragraph-small text-foreground-danger"
									>{changeState.error}</span
								>
							{/if}
						{/if}
						{#if auth.currentDid}
							<Button
								icon={subToggling ? Spinner : subscribed ? BellMinus : BellPlus}
								disabled={subLoading || subToggling}
								hideLabelOnMobile
								onclick={toggleSubscription}
								data-subscribed={subscribed}
								data-pending={subToggling}
							>
								{#if subToggling}
									{subscribed ? "Unsubscribing..." : "Subscribing..."}
								{:else}
									{subscribed ? "Unsubscribe" : "Subscribe"}
								{/if}
							</Button>
							{#if subError}
								<span
									role="status"
									class="typography-paragraph-small text-foreground-danger"
									>{subError}</span
								>
							{/if}
						{/if}
					{/snippet}
				</Ticket>
			</Card>
		{/if}
		<ConfirmModal
			bind:open={closeConfirmOpen}
			title="Close this issue?"
			description="You can reopen it at any time."
			confirmLabel="Close issue"
			onconfirm={confirmClose}
		/>

		<CommentSection
			bind:threads={comments}
			subjectUri={issue.uri}
			subjectCid={issue.cid}
			markup={props.markup}
			knot={props.repo.knot ? knot : undefined}
			class="mt-md"
		/>
	</div>
	<aside class="pt-xs max-sm:hidden lg:w-48 lg:shrink-0">
		{@render labelPanel("vertical")}
	</aside>
</div>
