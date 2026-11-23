<script module lang="ts">
	import type { MarkdownMention } from "#lib/api/markupMentions.ts";
	import type { Moderation } from "#lib/api/moderationLabels.ts";
	import type { ReactionGroup } from "#lib/components/reaction/reactions.ts";
	import type { Person } from "#lib/components/repo/tickets/TicketInfoBar.svelte";

	export interface IssueData {
		uri: string;
		cid?: string;
		rkey: string;
		title: string;
		body: string;
		mentions?: MarkdownMention[];
		state: "open" | "closed" | "completed";
		authorDid: string;
		authorHandle: string;
		createdAt: string;
		assignees: Person[];
		reactions: ReactionGroup[];
		moderation?: Moderation;
	}
</script>

<script lang="ts">
	import { untrack } from "svelte";
	import { MediaQuery } from "svelte/reactivity";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import Ban from "$icon/ban";
	import ChevronDown from "$icon/chevron-down";
	import CircleCheck from "$icon/circle-check";
	import CircleDot from "$icon/circle-dot";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { cobRefOf } from "#lib/api/cob.ts";
	import type { Blob } from "@atcute/lexicons/interfaces";
	import type { TicketState } from "#lib/api/records.ts";
	import StaleReload from "#lib/components/ui/StaleReload.svelte";
	import {
		editTicket,
		eraseTicket,
		setTicketAssignees,
		setTicketState
	} from "#lib/api/ticket.ts";
	import { didOf } from "#lib/api/syntax.ts";
	import { knotFor } from "#lib/api/repo.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { getNotifications } from "#lib/notifications.svelte.ts";
	import CommentSection from "#lib/components/comment/CommentSection.svelte";
	import ModerationNotice from "#lib/components/moderation/ModerationNotice.svelte";
	import { createAuthorGate } from "#lib/components/moderation/gate.svelte.ts";
	import type { CommentPage } from "#lib/components/comment/comments.ts";
	import { NO_SUBJECT_LABELS, type SubjectLabels } from "#lib/api/labels.ts";
	import SubjectLabelPanel from "#lib/components/repo/SubjectLabelPanel.svelte";
	import Ticket from "#lib/components/repo/tickets/Ticket.svelte";
	import AssigneeField, {
		sameAssignees
	} from "#lib/components/repo/tickets/AssigneeField.svelte";
	import User from "#lib/components/ui/User.svelte";
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";
	import EntitySubscribeButton from "#lib/components/repo/EntitySubscribeButton.svelte";
	import type { RepoInfo } from "#lib/components/repo/types.ts";
	import Button, { buttonIcon } from "#lib/components/ui/Button.svelte";
	import ButtonGroup from "#lib/components/ui/ButtonGroup.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import ConfirmModal from "#lib/components/ui/ConfirmModal.svelte";
	import { mobile } from "#lib/mobile.svelte.ts";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { setMentionPeople, type MentionPerson } from "#lib/components/ui/mentionPeople.ts";
	import type { MarkupContext } from "#lib/markup/paths.ts";
	import { mockTicketEvents } from "#lib/components/repo/tickets/mockTicketEvents.ts";

	interface Props {
		issue: IssueData;
		comments: CommentPage;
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
	let comments = $state<CommentPage>(untrack(() => props.comments));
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
		for (const { comment } of comments.inputs) {
			if (people.some((person) => person.did === comment.authorDid)) continue;
			people.push({ did: comment.authorDid, handle: comment.authorHandle });
		}
		return people;
	});

	setMentionPeople(() => participants);

	const entityUri = $derived(issue.uri);
	const notifiedByDefault = $derived(
		!!auth.currentDid &&
			(auth.currentDid === issue.authorDid || auth.currentDid === props.repo.ownerDid)
	);

	$effect(() => {
		void notifications.markEntityVisited(entityUri);
	});

	const issuesBase = $derived(`/${props.repo.ownerHandle}/${props.repo.name}/issues`);

	const knot = $derived(knotFor(props.repo.knot));

	const narrow = new MediaQuery("width <= 45rem");
	const labels = $derived(props.labels ?? NO_SUBJECT_LABELS);
	const hasLabels = $derived(
		labels.definitions.some((definition) => labels.applied[definition.uri]?.length)
	);

	const events = $derived(
		mockTicketEvents({
			uri: issue.uri,
			title: issue.title,
			state: issue.state,
			createdAt: issue.createdAt,
			author: { did: issue.authorDid, handle: issue.authorHandle },
			owner: { did: props.repo.ownerDid, handle: props.repo.ownerHandle },
			assignee: issue.assignees[0]?.did
				? { ...issue.assignees[0], did: issue.assignees[0].did }
				: undefined,
			labelNames: labels.definitions
				.filter((definition) => labels.applied[definition.uri]?.length)
				.map((definition) => definition.value.name),
			commentTimes: comments.inputs
				.filter((input) => input.replyTo === null)
				.map((input) => input.comment.createdAt),
			repoPath: `/${props.repo.ownerHandle}/${props.repo.name}`
		})
	);
	const timelineEmpty = $derived(!events.length && !comments.inputs.length);

	const updateIssue = async ({
		title,
		body,
		blobs,
		mentions
	}: {
		title: string;
		body: string;
		blobs: Blob[];
		mentions: MarkdownMention[];
	}) => {
		const agent = auth.agent;
		if (!agent) throw new Error("Sign in to edit this issue.");
		const written = await editTicket(agent, knot, cobRefOf(issue), {
			title,
			body,
			blobs,
			mentions
		});
		if (props.bobbinUrl) {
			await awaitIndexedOrSaved(createBobbinClient({ serviceUrl: props.bobbinUrl }), written);
		}
		issue = { ...issue, cid: written.cid, title, body, mentions: written.value.body?.mentions };
	};

	let assigneeDraft = $derived(issue.assignees);

	const assign = async (people: Person[]) => {
		try {
			const agent = auth.agent;
			if (!agent) throw new Error("Sign in to assign this issue.");
			const written = await setTicketAssignees(
				agent,
				knot,
				cobRefOf(issue),
				people.flatMap((person) => (person.did ? [didOf(person.did)] : []))
			);
			issue = { ...issue, cid: written.cid, assignees: people };
			if (props.bobbinUrl) {
				await awaitIndexedOrSaved(
					createBobbinClient({ serviceUrl: props.bobbinUrl }),
					written
				);
			}
		} catch (cause) {
			assigneeDraft = issue.assignees;
			throw cause;
		}
	};

	const assigning = createAction(assign);

	const canChangeState = $derived(
		Boolean(auth.currentDid) && (auth.currentDid === issue.authorDid || Boolean(props.canPush))
	);

	const changeState = createAction(async (next: TicketState) => {
		const agent = auth.agent;
		if (!agent) return;
		const written = await setTicketState(agent, knot, cobRefOf(issue), next);
		// the next write needs this cid, so take it before bobbin catches up
		issue = { ...issue, state: next, cid: written.cid };
		if (props.bobbinUrl) {
			await awaitIndexedOrSaved(createBobbinClient({ serviceUrl: props.bobbinUrl }), written);
		}
	});

	const baseId = $props.id();
	const actionsHeadingId = `${baseId}-actions`;
	const assigneeHeadingId = `${baseId}-assignees`;

	let closeConfirmOpen = $state(false);
	let closeTarget = $state<Extract<TicketState, "closed" | "completed">>("closed");

	const requestClose = (state: Extract<TicketState, "closed" | "completed">) => {
		if (mobile.current) {
			closeTarget = state;
			closeConfirmOpen = true;
		} else {
			changeState.run(state);
		}
	};

	const confirmClose = () => {
		closeConfirmOpen = false;
		changeState.run(closeTarget);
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

{#snippet labelPanel(summarize: boolean)}
	<SubjectLabelPanel
		{summarize}
		subject={issue.uri}
		subjectCid={issue.cid}
		isOwner={auth.currentDid === props.repo.ownerDid}
		knot={props.repo.knot ? knot : undefined}
		{labels}
		listHref={issuesBase}
		settingsHref={`/${props.repo.ownerHandle}/${props.repo.name}/settings#labels`}
		canEdit={props.canPush}
		onwritten={(cid) => (issue = { ...issue, cid })}
	/>
{/snippet}

{#snippet stateChange(full: boolean)}
	{#if canChangeState}
		{#if issue.state === "open"}
			<ButtonGroup class={full ? "w-full" : "shrink-0"}>
				<Button
					class="flex-1"
					icon={Ban}
					disabled={changeState.loading}
					loading={changeState.loading}
					onclick={() => requestClose("closed")}
				>
					Close issue
				</Button>
				<Dropdown variant="button" square align="right" label="Close options">
					{#snippet trigger()}
						<ChevronDown class={buttonIcon()} />
					{/snippet}
					<DropdownItem icon={CircleCheck} onclick={() => requestClose("completed")}>
						Mark as completed
					</DropdownItem>
				</Dropdown>
			</ButtonGroup>
		{:else}
			<Button
				icon={changeState.loading ? Spinner : CircleDot}
				disabled={changeState.loading}
				onclick={() => changeState.run("open")}
				class={full ? "w-full" : "shrink-0"}
			>
				Reopen issue
			</Button>
		{/if}
		{#if changeState.error}
			<span
				data-testid="stateChangeError"
				role="status"
				class="typography-paragraph-small text-foreground-danger">{changeState.error}</span
			>
		{/if}
		<StaleReload cause={changeState.cause} />
	{/if}
{/snippet}

{#snippet subscribeItem()}
	<EntitySubscribeButton
		{entityUri}
		{notifiedByDefault}
		bobbinUrl={props.bobbinUrl}
		variant="menuitem"
	/>
{/snippet}

{#snippet trail()}
	{#if props.canPush || hasLabels}
		{@render labelPanel(true)}
	{/if}
	<div class="ml-auto flex shrink-0 items-center gap-xs">{@render stateChange(false)}</div>
{/snippet}

<div class="flex flex-col gap-md min-[45.0625rem]:flex-row min-[45.0625rem]:items-start">
	<div class="min-w-0 flex-1">
		{#if gate.masked}
			<Card>
				<ModerationNotice {gate} size="regular" />
			</Card>
		{:else}
			<Card>
				<Ticket
					ticket={{
						uri: issue.uri,
						cid: issue.cid ?? "",
						rkey: issue.rkey,
						title: issue.title,
						body: issue.body,
						mentions: issue.mentions,
						state: issue.state,
						author: { did: issue.authorDid, handle: issue.authorHandle },
						createdAt: issue.createdAt,
						targetBranch: undefined
					}}
					markup={props.markup}
					knot={props.repo.knot ? knot : undefined}
					reactions={issue.reactions}
					reactionsAlwaysShow
					assignees={issue.assignees}
					assigneeOptions={participants}
					canEditAssignee={props.canPush && narrow.current}
					onAssigneesChange={assign}
					onedit={updateIssue}
					ondelete={removeIssue}
					canDelete={props.canPush}
					actionTrail={narrow.current ? trail : undefined}
					menuItems={narrow.current ? subscribeItem : undefined}
				/>
			</Card>
		{/if}
		<ConfirmModal
			bind:open={closeConfirmOpen}
			title={closeTarget === "completed"
				? "Mark this issue as completed?"
				: "Close this issue?"}
			description="You can reopen it at any time."
			confirmLabel={closeTarget === "completed" ? "Mark as completed" : "Close issue"}
			onconfirm={confirmClose}
		/>

		<CommentSection
			bind:comments
			{events}
			subjectUri={issue.uri}
			subjectCid={issue.cid}
			bobbinUrl={props.bobbinUrl}
			markup={props.markup}
			knot={props.repo.knot ? knot : undefined}
			class={timelineEmpty || comments.cursor ? "mt-md" : undefined}
		/>
	</div>
	<aside
		class="flex flex-col gap-lg pt-xs max-[45.0625rem]:hidden min-[45.0625rem]:sticky min-[45.0625rem]:top-md min-[45.0625rem]:w-60 min-[45.0625rem]:shrink-0"
	>
		{@render labelPanel(false)}
		<section aria-labelledby={assigneeHeadingId} class="flex w-full flex-col gap-xs">
			<h3
				id={assigneeHeadingId}
				class="pr-xs typography-paragraph-small font-medium text-foreground-muted"
			>
				Assignees
			</h3>
			{#if props.canPush}
				<AssigneeField
					bind:value={assigneeDraft}
					people={participants}
					disabled={assigning.loading}
					onclose={() => {
						if (!sameAssignees(assigneeDraft, issue.assignees))
							void assigning.run(assigneeDraft);
					}}
				/>
				{#if assigning.error}
					<span role="status" class="typography-paragraph-small text-foreground-danger"
						>{assigning.error}</span
					>
				{/if}
				<StaleReload cause={assigning.cause} />
			{:else if issue.assignees.length > 0}
				{#each issue.assignees as assignee (assignee.did ?? assignee.handle)}
					{#if assignee.did}
						<ProfilePopover identifier={assignee.did}>
							<User
								handle={assignee.handle}
								did={assignee.did}
								link
								class="max-w-full"
							/>
						</ProfilePopover>
					{/if}
				{/each}
			{:else}
				<span class="typography-paragraph-small text-foreground-muted">No one assigned</span
				>
			{/if}
		</section>
		{#if canChangeState || auth.currentDid}
			<section aria-labelledby={actionsHeadingId} class="flex w-full flex-col gap-xs">
				<h3
					id={actionsHeadingId}
					class="pr-xs typography-paragraph-small font-medium text-foreground-muted"
				>
					Actions
				</h3>
				<EntitySubscribeButton
					{entityUri}
					{notifiedByDefault}
					bobbinUrl={props.bobbinUrl}
					variant="block"
				/>
				{@render stateChange(true)}
			</section>
		{/if}
	</aside>
</div>
