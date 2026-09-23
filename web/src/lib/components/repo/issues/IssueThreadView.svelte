<script module lang="ts">
	import type { ReactionGroup } from "$lib/components/reaction/reactions";

	export interface IssueData {
		uri: string;
		cid?: string;
		rkey: string;
		title: string;
		body: string;
		bodyHtml: string | null;
		state: "open" | "closed";
		authorDid: string;
		authorHandle: string;
		createdAt: string;
		reactions: ReactionGroup[];
	}
</script>

<script lang="ts">
	import { untrack } from "svelte";
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import type { ResolvedPathname } from "$app/types";
	import BellMinus from "$icon/bell-minus";
	import BellPlus from "$icon/bell-plus";
	import { createBobbinClient } from "$lib/api/client";
	import {
		deleteSubscription,
		ensureEntitySubscription,
		getSubscriptionRkey
	} from "$lib/api/graph";
	import { deleteIssue, putIssue, type IssueRecord } from "$lib/api/issue";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "$lib/api/awaitRecord";
	import { getAuth } from "$lib/auth.svelte";
	import { getNotifications } from "$lib/notifications.svelte";
	import CommentSection from "$lib/components/comment/CommentSection.svelte";
	import type { CommentThread } from "$lib/components/comment/comments";
	import LabelPanel from "$lib/components/repo/LabelPanel.svelte";
	import Ticket from "$lib/components/repo/tickets/Ticket.svelte";
	import type { RepoInfo } from "$lib/components/repo/types";
	import Button from "$lib/components/ui/Button.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import { setMentionPeople, type MentionPerson } from "$lib/components/ui/mentionPeople";
	import { renderMarkup } from "$lib/markup";
	import type { MarkupContext } from "$lib/markup/paths";
	import type { Did } from "@atcute/lexicons/syntax";

	interface Props {
		issue: IssueData;
		comments: CommentThread[];
		markup: MarkupContext;
		repo: RepoInfo;
		bobbinUrl?: string;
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

	const entityUri = $derived(`at://${issue.authorDid}/sh.tangled.repo.issue/${issue.rkey}`);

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

	const mockLabelColors = [
		{ name: "enhancement", color: "#06b6d4" },
		{ name: "bugfix", color: "#ef4444" },
		{ name: "svelte", color: "#f97316" },
		{ name: "js", color: "#eab308" },
		{ name: "fe", color: "#2563eb" },
		{ name: "api", color: "#a21caf" },
		{ name: "pipelines", color: "#22d3ee" },
		{ name: "workflows", color: "#6b7280" }
	];

	const allMockLabels = $derived(
		mockLabelColors.map((label) => ({
			...label,
			href: `${issuesBase}?label=${encodeURIComponent(label.name)}` as ResolvedPathname
		}))
	);

	let mockLabelNames = $state(mockLabelColors.map((label) => label.name));

	const mockLabels = $derived(
		allMockLabels.filter((label) => mockLabelNames.includes(label.name))
	);

	const updateIssue = async ({ title, body }: { title: string; body: string }) => {
		const agent = await auth.agentFor(issue.authorDid as Did);
		const record: IssueRecord = {
			$type: "sh.tangled.repo.issue",
			repo: (props.repo.repoDid ?? "") as IssueRecord["repo"],
			title,
			body,
			createdAt: issue.createdAt
		};
		const written = await putIssue(agent, issue.rkey, record);
		if (props.bobbinUrl) {
			await awaitIndexedOrSaved(createBobbinClient({ serviceUrl: props.bobbinUrl }), written);
		}
		const bodyHtml = body ? await renderMarkup(body, props.markup).catch(() => null) : null;
		issue = { ...issue, title, body, bodyHtml };
	};

	const removeIssue = async () => {
		const agent = await auth.agentFor(issue.authorDid as Did);
		const { uri } = await deleteIssue(agent, issue.rkey);
		if (props.bobbinUrl) {
			await awaitDeletedRecord(createBobbinClient({ serviceUrl: props.bobbinUrl }), uri);
		}
		await goto(resolve(issuesBase as "/"));
	};
</script>

<svelte:head>
	<title
		>{issue.title} &middot; Issue #{issue.rkey} &middot; {props.repo.ownerHandle}/{props.repo
			.name} &middot; Tangled</title
	>
</svelte:head>

<div>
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
			reactions={issue.reactions}
			reactionsAlwaysShow
			onedit={updateIssue}
			ondelete={removeIssue}
		>
			{#snippet extraActions()}
				{#if auth.currentDid}
					<Button
						icon={subToggling ? Spinner : subscribed ? BellMinus : BellPlus}
						disabled={subLoading || subToggling}
						onclick={toggleSubscription}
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
			{#snippet labels()}
				<LabelPanel
					labels={mockLabels}
					allLabels={allMockLabels}
					canEdit
					onLabelsChange={(names) => (mockLabelNames = names)}
				/>
			{/snippet}
		</Ticket>
	</Card>

	<CommentSection
		bind:threads={comments}
		subjectUri={issue.uri}
		subjectCid={issue.cid}
		markup={props.markup}
		class="mt-md"
	/>
</div>
