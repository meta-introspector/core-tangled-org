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
	import BellMinus from "$icon/bell-minus";
	import BellPlus from "$icon/bell-plus";
	import { createBobbinClient } from "$lib/api/client";
	import {
		deleteSubscription,
		ensureEntitySubscription,
		getSubscriptionRkey
	} from "$lib/api/graph";
	import { deleteIssue, putIssue, type IssueRecord } from "$lib/api/issue";
	import { getAuth } from "$lib/auth.svelte";
	import { getNotifications } from "$lib/notifications.svelte";
	import CommentBox from "$lib/components/comment/CommentBox.svelte";
	import CommentList from "$lib/components/comment/CommentList.svelte";
	import type { CommentThread, ThreadInput } from "$lib/components/comment/comments";
	import IssueLabelPanel from "$lib/components/repo/issues/IssueLabelPanel.svelte";
	import Ticket from "$lib/components/repo/tickets/Ticket.svelte";
	import type { RepoInfo } from "$lib/components/repo/types";
	import Button from "$lib/components/ui/Button.svelte";
	import SignupPrompt from "$lib/components/ui/SignupPrompt.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import TabPanel from "$lib/components/ui/TabPanel.svelte";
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

	const insertComment = ({ comment, replyTo }: ThreadInput) => {
		if (replyTo === null) {
			comments = [...comments, { self: comment, replies: [] }];
		} else {
			comments = comments.map((thread) =>
				thread.self.uri === replyTo
					? { ...thread, replies: [...thread.replies, comment] }
					: thread
			);
		}
	};

	const updateComment = ({ comment }: ThreadInput) => {
		comments = comments.map((thread) => ({
			self: thread.self.uri === comment.uri ? comment : thread.self,
			replies: thread.replies.map((reply) => (reply.uri === comment.uri ? comment : reply))
		}));
	};

	const removeComment = (uri: string) => {
		comments = comments
			.map((thread) => {
				if (thread.self.uri === uri) {
					return thread.replies.length
						? {
								...thread,
								self: { ...thread.self, body: "", bodyHtml: null, deleted: true }
							}
						: null;
				}
				return { ...thread, replies: thread.replies.filter((reply) => reply.uri !== uri) };
			})
			.filter((thread) => thread !== null);
	};

	const updateIssue = async ({ title, body }: { title: string; body: string }) => {
		const agent = await auth.agentFor(issue.authorDid as Did);
		const record: IssueRecord = {
			$type: "sh.tangled.repo.issue",
			repo: (props.repo.repoDid ?? "") as IssueRecord["repo"],
			title,
			body,
			createdAt: issue.createdAt
		};
		await putIssue(agent, issue.rkey, record);
		const bodyHtml = body ? await renderMarkup(body, props.markup).catch(() => null) : null;
		issue = { ...issue, title, body, bodyHtml };
	};

	const removeIssue = async () => {
		const agent = await auth.agentFor(issue.authorDid as Did);
		await deleteIssue(agent, issue.rkey);
		await goto(resolve(issuesBase as "/"));
	};
</script>

<svelte:head>
	<title
		>{issue.title} &middot; Issue #{issue.rkey} &middot; {props.repo.ownerHandle}/{props.repo
			.name} &middot; Tangled</title
	>
</svelte:head>

<div class="grid grid-cols-1 gap-4 lg:grid-cols-10">
	<div class="lg:col-span-8">
		<TabPanel>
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
			</Ticket>
		</TabPanel>

		<div class="mt-4 flex flex-col gap-4">
			<CommentList
				threads={comments}
				subjectUri={issue.uri}
				subjectCid={issue.cid}
				markup={props.markup}
				onsubmitted={insertComment}
				onedited={updateComment}
				ondeleted={removeComment}
			/>

			{#if auth.currentUser}
				<CommentBox
					subjectUri={issue.uri}
					subjectCid={issue.cid}
					authorDid={auth.currentUser.did}
					authorHandle={auth.currentUser.handle}
					markup={props.markup}
					onsubmitted={insertComment}
				/>
			{:else}
				<SignupPrompt />
			{/if}
		</div>
	</div>

	<div class="lg:col-span-2">
		<IssueLabelPanel />
	</div>
</div>
