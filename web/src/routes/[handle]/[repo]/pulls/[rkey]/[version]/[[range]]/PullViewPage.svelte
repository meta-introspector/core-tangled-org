<script lang="ts">
	import { browser } from "$app/environment";
	import { tick } from "svelte";
	import { MediaQuery } from "svelte/reactivity";
	import { prefersReducedMotion } from "svelte/motion";
	import Meta from "$lib/components/seo/Meta.svelte";
	import { pullCard } from "$lib/seo/og";
	import { goto, replaceState } from "$app/navigation";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import BellPlus from "$icon/bell-plus";
	import BellMinus from "$icon/bell-minus";
	import ChevronUp from "$icon/chevron-up";
	import ChevronDown from "$icon/chevron-down";
	import ChevronsLeftRightEllipsis from "$icon/chevrons-left-right-ellipsis";
	import FileDiff from "$icon/file-diff";
	import Layers from "$icon/layers";
	import TriangleAlert from "$icon/triangle-alert";
	import ArrowDown from "$icon/arrow-down";
	import IterationCcw from "$icon/iteration-ccw";
	import PanelRightClose from "$icon/panel-right-close";
	import MessagesSquare from "$icon/messages-square";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "$lib/api/awaitRecord";
	import { createBobbinClient } from "$lib/api/client";
	import {
		deleteSubscription,
		ensureEntitySubscription,
		getSubscriptionRkey
	} from "$lib/api/graph";
	import { createComment, editComment } from "$lib/api/comment";
	import { mergeCheck } from "$lib/api/gitmirror";
	import { createPatch, deleteBranch, mergePull } from "$lib/api/pull";
	import { editTicket, eraseTicket, setTicketState } from "$lib/api/ticket";
	import { gitTarget } from "$lib/api/gitclient";
	import { repoBranches } from "$lib/api/repoIndex";
	import { getPatchStream } from "$lib/api/patchStream";
	import { knotFor, resolveRepoKnot } from "$lib/api/repo";
	import { rkeyFromUri } from "$lib/api/uri";
	import { loadDiff, type RepoDiffDeps, type RepoDiffSpec } from "$lib/api/repoDiff";
	import { fileAnchor } from "$lib/components/repo/fileAnchor.svelte";
	import type { PullView as PullRouteView } from "$lib/api/pullRoute";
	import { formatPatchUrl, getMergeBase, getRef } from "$lib/api/knotmirror";
	import { createAction, createLoad } from "$lib/action.svelte";
	import ResizeHandle from "$lib/components/ui/ResizeHandle.svelte";
	import { getAuth } from "$lib/auth.svelte";
	import { getNotifications } from "$lib/notifications.svelte";
	import { previewMarkup } from "$lib/markup";
	import RepoTabs from "$lib/components/repo/RepoTabs.svelte";
	import Ticket from "$lib/components/repo/tickets/Ticket.svelte";
	import type { Person } from "$lib/components/repo/tickets/TicketInfoBar.svelte";
	import Card from "$lib/components/ui/Card.svelte";
	import type { Did } from "@atcute/lexicons/syntax";
	import { cobRefOf, readCob } from "$lib/api/cob";
	import type { TicketRecord, TicketState } from "$lib/api/records";
	import { atUriOf, didOf, gitOidOf } from "$lib/api/syntax";
	import type { CommentView } from "$lib/components/comment/comments";
	import Button from "$lib/components/ui/Button.svelte";
	import Segment from "$lib/components/ui/Segment.svelte";
	import SegmentedControl from "$lib/components/ui/SegmentedControl.svelte";
	import Separator from "$lib/components/ui/Separator.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import Spinner from "$lib/components/ui/Spinner.svelte";
	import ErrorAlert from "$lib/components/ui/Error.svelte";
	import DiffView from "$lib/components/repo/DiffView.svelte";
	import PullDiscussion from "$lib/components/repo/pulls/PullDiscussion.svelte";
	import { setMentionPeople } from "$lib/components/ui/mentionPeople";
	import PullReviewCommentForm from "$lib/components/repo/pulls/PullReviewCommentForm.svelte";
	import type { Range } from "$lib/components/ui/RangeSelector.svelte";
	import type { CommitSummary } from "$lib/components/repo/types";
	import PullActions from "$lib/components/repo/pulls/PullActions.svelte";
	import PullApproveCi, {
		type PullCiApproval
	} from "$lib/components/repo/pulls/PullApproveCi.svelte";
	import PullCommitListHeader from "$lib/components/repo/pulls/PullCommitListHeader.svelte";
	import PullCommitList from "$lib/components/repo/pulls/PullCommitList.svelte";
	import PullVersionSheet from "$lib/components/repo/pulls/PullVersionSheet.svelte";
	import SubjectLabelPanel from "$lib/components/repo/SubjectLabelPanel.svelte";
	import type { PageData } from "./$types";
	import {
		CROSSFADE_DURATION,
		CROSSFADE_EASING,
		RAIL_DURATION,
		RAIL_EASING,
		railEasing
	} from "$lib/motion/spring";
	import { revealWidth } from "$lib/motion/reveal";
	import { plural } from "$lib/format";

	type PullViewData = PageData &
		Exclude<Awaited<PageData["page"]>, { redirectTo: string }> & {
			view: PullRouteView;
			uri: string;
			// the spindle reads behind this aren't wired yet, so the CI approval stays
			// hidden until the load starts filling it in
			ci?: PullCiApproval;
		};

	interface Props {
		data: PullViewData | Promise<PullViewData>;
	}

	let { data: dataProp }: Props = $props();
	setMentionPeople(() => participants);
	const data = $derived(await dataProp);

	const auth = getAuth();
	const notifications = getNotifications();

	let pull = $derived(data.pull);
	let view = $derived(data.view);

	const isAuthor = $derived(auth.currentDid === pull.author.did);
	const isForkBased = $derived(data.sourceRepoDid !== data.repo.repoDid);

	const canPush = $derived((await data.viewerAccess).canPush);
	const labels = $derived(await data.labels);
	const hasLabels = $derived(
		labels.definitions.some((definition) => labels.applied[definition.uri]?.length)
	);

	const pullState = $derived(pull.state);
	const head = $derived(pull.versions.at(-1)?.head);

	const entityUri = $derived(pull.uri);

	$effect(() => {
		void notifications.markEntityVisited(entityUri);
	});

	let subscribed = $state(false);
	let subLoading = $state(true);
	let subToggling = $state(false);
	let subRkey = $state<string | null>(null);
	let subError = $state<string | null>(null);

	$effect(() => {
		const bobbinUrl = data.publicConfig?.bobbinUrl;
		const did = auth.currentDid;
		if (!bobbinUrl || !did) {
			subscribed = false;
			subRkey = null;
			subLoading = false;
			return;
		}
		let cancelled = false;
		subLoading = true;
		subError = null;
		const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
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
		const bobbinUrl = data.publicConfig?.bobbinUrl;
		if (!agent || !did || !bobbinUrl || subLoading || subToggling) return;
		subError = null;
		subToggling = true;
		const ctx = createBobbinClient({ serviceUrl: bobbinUrl });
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

	const check = createLoad(async () => {
		if (pullState !== "open" || !data.repo.repoDid || !head) return undefined;
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		// resolve target branch to raw commit ID
		const target = await getRef(bobbin, {
			repo: data.repo.repoDid,
			ref: `refs/heads/${pull.targetBranch}`
		});
		return await mergeCheck(bobbin, {
			targetRepo: data.repo.repoDid as Did,
			targetCommit: target.oid,
			sourceRepo: data.sourceRepoDid as Did,
			sourceCommit: head
		});
	});

	const CONFLICT_PREVIEW_COUNT = 10;

	let allConflictsShown = $state(false);
	let conflictsPreviewHeight = $state<number | undefined>(undefined);

	// gitmirror lists one entry per conflict class, so a filename can repeat
	const conflicts = $derived(
		(check.data?.conflicts ?? []).filter(
			({ filename }, i, all) => all.findIndex((c) => c.filename === filename) === i
		)
	);
	const shownConflicts = $derived(
		allConflictsShown ? conflicts : conflicts.slice(0, CONFLICT_PREVIEW_COUNT)
	);
	const hiddenConflictCount = $derived(conflicts.length - shownConflicts.length);

	const short = (hash: string) => hash.slice(0, 8);

	let pullsBase = $derived(resolve(`/${data.repo.ownerHandle}/${data.repo.name}/pulls` as "/"));
	let href = $derived((version: number | string, change?: string) =>
		resolve(
			`/${data.repo.ownerHandle}/${data.repo.name}/pulls/${pull.rkey}/${version}${change ? `/${change}` : ""}` as "/"
		)
	);
	const versionRange = $derived<Range>({
		start: view.mode === "diff" ? view.version : view.oldVersion,
		end: view.version
	});
	const isInterdiff = $derived(versionRange.start != versionRange.end);

	let comments = $derived(data.comments);
	let commits = $derived(data.commits);

	const participants = $derived.by(() => {
		const people: { did: string; handle?: string }[] = [pull.author];
		for (const comment of comments) {
			if (people.some((person) => person.did === comment.authorDid)) continue;
			people.push({ did: comment.authorDid, handle: comment.authorHandle });
		}
		return people;
	});

	let mockAssignee = $state<Person | undefined>();

	const targetBranches = createLoad(async () => {
		if (!browser || auth.currentDid !== data.pull.author.did) return [];
		return repoBranches(gitTarget(data.publicConfig, data.repo, globalThis.fetch));
	});

	// the knot edits the target branch, so this stand-in isn't needed
	// let mockTargetBranch = $state<string | undefined>();

	const targetBranchLives = createLoad(async () => {
		if (!browser || !data.repo.repoDid) return false;
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		try {
			await getRef(bobbin, {
				repo: data.repo.repoDid,
				ref: `refs/heads/${pull.targetBranch}`
			});
			return true;
		} catch {
			return false;
		}
	});

	const targetBranchHref = $derived(
		targetBranchLives.data
			? resolve(
					`/${data.repo.ownerHandle}/${data.repo.name}/tree/${encodeURIComponent(pull.targetBranch)}` as "/"
				)
			: undefined
	);

	// the commit rows are `[...commits, "base"]`, newest first, so row 0 is the newest commit
	// and row `commits.length` is the base marker -- the exclusive bottom of a range
	const rowOf = (hash: string) => {
		const row = commits.findIndex((commit) => commit.hash === hash);
		return row !== -1 ? row : undefined;
	};

	// hold the committed range until navigation lands
	let stagedRange = $state<Range | null>(null);
	let stagedWhole = $state<boolean | null>(null);
	$effect(() => {
		// `pendingRange` is written but never read here, so this can't retrigger itself
		void data.view;
		stagedRange = null;
		stagedWhole = null;
	});

	const commitRange = $derived<Range>(
		stagedRange ??
			(view.mode === "diff"
				? { start: rowOf(view.head) ?? 0, end: rowOf(view.base) ?? commits.length }
				: { start: 0, end: commits.length }) // interdiff doesn't use commitRange
	);

	const commitWhole = $derived(stagedWhole ?? page.params.range === undefined);

	// rows are newest-first and `end` names the base marker, so in range is [start, end)
	const inCommitRange = (commit: CommitSummary) => {
		const row = rowOf(commit.hash);
		return row !== undefined && row >= commitRange.start && row < commitRange.end;
	};

	// resolving a range against the commit list is arithmetic, so this never leaves the page
	const inPage = { noScroll: true, keepFocus: true };

	const confirmVersions = ({ start, end }: Range) => {
		void goto(href(start === end ? `${start}` : `${start}..${end}`), inPage);
	};

	const confirmCommits = ({ start, end }: Range, whole: boolean) => {
		stagedRange = { start, end };
		stagedWhole = whole;
		const head = commits[start]?.hash ?? commits[0]?.hash ?? "";
		const base = commits[end]?.hash ?? "";
		void goto(href(view.version, whole ? undefined : `${short(base)}..${short(head)}`), inPage);
	};

	const confirmChangeId = (changeId: string) => {
		void goto(
			href(`${versionRange.start}..${versionRange.end}`, changeId || undefined),
			inPage
		);
	};

	const currentCommit = $derived(
		view.mode === "diff"
			? view.head
			: view.changeId
				? (commits.find((commit) => commit.changeId == view.changeId)?.hash ?? "")
				: view.to.head
	);

	const diffSpec = $derived<RepoDiffSpec>(
		view.mode === "diff"
			? {
					kind: "diff",
					repo: data.sourceRepoDid as Did,
					version: { base: view.base, head: view.head }
				}
			: {
					kind: "interdiff",
					repo: data.sourceRepoDid as Did,
					oldVersion: view.from,
					version: view.to,
					changeId: view.changeId || undefined
				}
	);

	const diffDeps = $derived<RepoDiffDeps>({
		ctx: createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		}),
		git: gitTarget(
			data.publicConfig,
			{ uri: data.repo.uri, repoDid: data.sourceRepoDid },
			globalThis.fetch
		)
	});

	const diff = createLoad(() => loadDiff(diffDeps, diffSpec));

	// Interdiff left trees exist only in mirror memory; format-patch requires a ref.
	const patchUrl = $derived(
		diffSpec.kind === "diff"
			? formatPatchUrl(diffDeps.git.ctx.serviceUrl, {
					repo: data.sourceRepoDid,
					from: diffSpec.version.base,
					to: diffSpec.version.head
				})
			: undefined
	);
	// Lookup rather than effect to avoid an undefined frame triggering duplicate fetches.
	const patch = $derived(browser && patchUrl ? getPatchStream(patchUrl) : undefined);

	let diffView = $state<{ jumpToFile: (path: string) => number | undefined }>();
	const conflictAnchor = (filename: string) =>
		diff.data?.files.some((file) => file.name === filename) ? fileAnchor(filename) : undefined;

	const jumpToConflict = (event: MouseEvent, filename: string, anchor: string) => {
		if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) return;
		event.preventDefault();
		// a hash on the page we are already on: nothing to resolve, nothing to load
		// eslint-disable-next-line svelte/no-navigation-without-resolve
		replaceState(anchor, page.state);
		tab = "files";
		void tick().then(() => diffView?.jumpToFile(filename));
	};

	let discussionOpen = $state(true);
	const DISCUSSION_WIDTH = 336;
	const DISCUSSION_MIN_WIDTH = 336;
	const DISCUSSION_MAX_WIDTH = 800;
	let discussionWidth = $state(DISCUSSION_WIDTH);
	let showChangeIds = $state(true);
	let formHeight = $state(0);

	const narrow = new MediaQuery("width < 40rem");
	const panelDuration = $derived(prefersReducedMotion.current ? 0 : RAIL_DURATION);
	const tabs = [
		{ id: "comments", label: "Comments", icon: MessagesSquare },
		{ id: "commits", label: "Commits", icon: Layers },
		{ id: "files", label: "Files", icon: FileDiff }
	] as const;
	let tab = $state<(typeof tabs)[number]["id"]>("comments");
	let detailsOpen = $state(true);
	let versionSheetOpen = $state(false);

	const versionLabel = $derived(
		isInterdiff
			? `Version #${versionRange.start} → #${versionRange.end}`
			: `Version #${versionRange.end}`
	);

	$effect(() => {
		const root = document.documentElement;
		root.style.setProperty("--pull-dock", `${formHeight}px`);
		return () => root.style.removeProperty("--pull-dock");
	});

	const JUMP_MIN_COMMENTS = 10;
	let atDiscussionEnd = $state(true);
	const watchDiscussionEnd = (node: HTMLElement) => {
		const observer = new IntersectionObserver(
			([entry]) => (atDiscussionEnd = entry.isIntersecting),
			{ rootMargin: `0px 0px -${formHeight}px 0px` }
		);
		observer.observe(node);
		return () => observer.disconnect();
	};
	const jumpToBottom = () =>
		window.scrollTo({
			top: document.documentElement.scrollHeight,
			behavior: prefersReducedMotion.current ? "instant" : "smooth"
		});

	const knot = $derived(knotFor(data.repo.knot));
	const pullUri = $derived(atUriOf(data.uri));

	const insertComment = async (body: string) => {
		const agent = auth.agent;
		const user = auth.currentUser;
		if (!agent || !user) return;
		const createdAt = new Date().toISOString();
		const saved = await createComment(agent, knot, { subject: cobRefOf(pull), text: body });
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		// ensure, not create: repeat commenting must not stack subscriptions
		const subscribeCtx = data.publicConfig?.bobbinUrl
			? createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl })
			: null;
		if (subscribeCtx) {
			ensureEntitySubscription(agent, subscribeCtx, user.did, data.uri).catch((err) => {
				console.error("Failed to auto-subscribe via PR comment:", err);
			});
		}
		comments = [
			...comments,
			{
				uri: saved.uri,
				cid: saved.cid,
				rkey: rkeyFromUri(saved.uri),
				authorDid: user.did,
				authorHandle: user.handle,
				createdAt,
				body,
				bodyHtml: await previewMarkup(body, data.markup).catch(() => null)
			}
		];
	};

	const updateComment = async (edited: CommentView) => {
		const agent = auth.agent;
		const user = auth.currentUser;
		if (!agent || !user) return;
		const saved = await editComment(agent, knot, atUriOf(edited.uri), edited.body);
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
	};

	const updatePull = async ({
		title,
		body,
		targetBranch
	}: {
		title: string;
		body: string;
		targetBranch?: string;
	}) => {
		const agent = auth.agent;
		if (!agent) return;
		const saved = await editTicket(agent, knot, pullUri, { title, body, targetBranch });
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		pull = {
			...pull,
			cid: saved.cid,
			title,
			body,
			bodyHtml: body ? await previewMarkup(body, data.markup).catch(() => null) : null,
			targetBranch: targetBranch ?? pull.targetBranch
		};
		// mockTargetBranch = targetBranch === pull.targetBranch ? undefined : targetBranch;
	};

	const removePull = async () => {
		const agent = auth.agent;
		if (!agent) return;
		await eraseTicket(agent, knot, cobRefOf(pull));
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitDeletedRecord(ctx, pullUri);
		}
		await goto(pullsBase);
	};

	const setStatus = createAction(async (state: Exclude<TicketState, "completed">) => {
		const agent = auth.agent;
		if (!agent) return;
		const saved = await setTicketState(agent, knot, pullUri, state);
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		pull = { ...pull, state, cid: saved.cid };
	});

	const doMerge = createAction(async () => {
		const agent = auth.agent;
		const patch = pull.versions.at(-1)?.uri;
		if (!agent || !patch) return;
		await mergePull(agent, knot, atUriOf(patch));
		// merging rewrites the ticket on the knot, so read the new cid back
		const merged = await readCob<TicketRecord>(knot, pullUri);
		pull = { ...pull, state: merged.value.state, cid: merged.cid };
	});

	const deleteSourceBranch = createAction(async () => {
		const agent = auth.agent;
		if (!agent || !sourceBranch) return;
		const sourceKnot = await (async () => {
			if (!isForkBased) return data.repo.knot;
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			const knot = await resolveRepoKnot(ctx, didOf(data.sourceRepoDid));
			if (!knot) throw new Error("Could not find the source repository's knot.");
			return knot;
		})();
		await deleteBranch(agent, data.publicConfig.bobbinUrl, sourceKnot, {
			repo: data.sourceRepoDid,
			branch: sourceBranch
		});
		sourceHead.update(() => undefined);
	});

	// TODO(boltless): wire source branch from latest patch
	const sourceBranch = "";

	const ciApproval = $derived(
		canPush &&
			pullState === "open" &&
			isForkBased &&
			data.repo.spindle &&
			data.ci &&
			!data.ci.hasPipeline
			? data.ci
			: null
	);

	// the branch tip lives outside the record, so it has to be resolved live
	const sourceHead = createLoad(async () => {
		if (!(isAuthor || canPush) || !sourceBranch) return undefined;
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		const branch = await getRef(bobbin, {
			repo: data.sourceRepoDid,
			ref: `refs/heads/${sourceBranch}`
		}).catch(() => undefined);
		return branch?.oid;
	});

	const canResubmit = $derived(Boolean(sourceHead.data) && sourceHead.data !== head);
	// TODO(pre-1.0): better ACL here
	const canDeleteBranch = $derived(
		Boolean(sourceHead.data) &&
			(isForkBased ? isAuthor : canPush) &&
			sourceBranch !== pull.targetBranch
	);

	const resubmit = createAction(async () => {
		const agent = auth.agent;
		const oid = sourceHead.data;
		if (!agent || !oid) return;
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		const mergeBase = await getMergeBase(bobbin, {
			repo: data.sourceRepoDid,
			base: pull.targetBranch,
			head: sourceBranch
		});
		const saved = await createPatch(agent, knot, pullUri, {
			base: gitOidOf(mergeBase.commit),
			head: gitOidOf(oid)
		});
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		await goto(href("latest"), { invalidateAll: true });
	});

	const pullTitle = $derived(pull.title || "Pull Request");
	const pullPageTitle = $derived(
		`${pullTitle} · Pull Request #${pull.rkey} · ${data.repo.ownerHandle}/${data.repo.name} · Tangled`
	);
	const pullDesc = $derived(
		pull.body?.trim()
			? pull.body.trim().slice(0, 160).replace(/\s+/g, " ")
			: `Pull request #${pull.rkey} in ${data.repo.ownerHandle}/${data.repo.name} on Tangled.`
	);
</script>

<Meta
	title={pullPageTitle}
	description={pullDesc}
	type="article"
	image={pullCard(data.repo, pull, data.comments?.length, data.publicConfig?.ogreUrl)}
/>

{#snippet labelPanel()}
	<SubjectLabelPanel
		subject={data.uri}
		repoUri={data.repo.uri}
		knot={data.repo.knot ? knot : undefined}
		{labels}
		listHref={pullsBase}
		settingsHref={`/${data.repo.ownerHandle}/${data.repo.name}/settings#labels`}
		canEdit={canPush}
		onwritten={(cid) => (pull = { ...pull, cid })}
	/>
{/snippet}

{#snippet commitActions()}
	{#if isAuthor && pullState === "open" && sourceBranch && canResubmit}
		<Button
			icon={IterationCcw}
			title="Resubmit pull request"
			disabled={resubmit.loading}
			loading={resubmit.loading}
			onclick={() => resubmit.run()}
		>
			Resubmit
		</Button>
	{/if}
	{#if ciApproval}
		<PullApproveCi
			changedWorkflows={ciApproval.changedWorkflows}
			approve={ciApproval.approve}
		/>
	{/if}
{/snippet}

<div
	class="flex items-stretch gap-none max-sm:flex-col max-sm:px-2xs max-sm:[--dock-bottom:calc(var(--pull-dock)+var(--spacing-xs))]"
>
	<div class="min-w-0 flex-1 space-y-xs py-md max-sm:pb-xs">
		<div>
			<RepoTabs
				repo={data.repo}
				counts={data.counts}
				access={data.viewerAccess}
				active="pulls"
			/>
			<!-- PR Body -->
			<Card class="space-y-lg">
				<Ticket
					ticket={pull}
					markup={data.markup}
					knot={data.repo.knot ? knot : undefined}
					{targetBranchHref}
					branches={targetBranches.data?.map((branch) => branch.name)}
					defaultBranch={targetBranches.data?.find((branch) => branch.isDefault)?.name}
					assignee={mockAssignee ?? pull.author}
					assigneeOptions={participants}
					canEditAssignee={canPush}
					onAssigneeChange={(person) => (mockAssignee = person)}
					onedit={updatePull}
					ondelete={removePull}
					collapsed={narrow.current && !detailsOpen}
					footer={canPush || hasLabels ? labelPanel : undefined}
				>
					{#snippet extraActions()}
						<Button
							icon={subToggling ? Spinner : subscribed ? BellMinus : BellPlus}
							disabled={subLoading || subToggling}
							class="max-sm:hidden"
							onclick={toggleSubscription}
						>
							{#if subToggling}
								{subscribed ? "Unsubscribing..." : "Subscribing..."}
							{:else}
								{subscribed ? "Unsubscribe" : "Subscribe"}
							{/if}
						</Button>
						<Button
							icon={subToggling ? Spinner : subscribed ? BellMinus : BellPlus}
							disabled={subLoading || subToggling}
							aria-label={subscribed ? "Unsubscribe" : "Subscribe"}
							title={subscribed ? "Unsubscribe" : "Subscribe"}
							class="sm:hidden"
							onclick={toggleSubscription}
						/>
						{#if subError}
							<span
								role="status"
								class="typography-paragraph-regular text-foreground-danger"
								>{subError}</span
							>
						{/if}
						{#if !discussionOpen}
							<Button
								variant="ghost"
								icon={MessagesSquare}
								class="max-sm:hidden"
								onclick={() => (discussionOpen = true)}
							/>
						{/if}
					{/snippet}
				</Ticket>
				<div class="flex flex-col items-end gap-sm sm:hidden">
					<Separator />
					<Button
						variant="ghost"
						icon={detailsOpen ? ChevronUp : ChevronDown}
						iconSide="right"
						onclick={() => (detailsOpen = !detailsOpen)}
					>
						{detailsOpen ? "Collapse details" : "Expand details"}
					</Button>
				</div>
			</Card>
		</div>
		<SegmentedControl bind:value={tab} label="Section" class="flex w-full sm:hidden">
			{#each tabs as { id, label, icon } (id)}
				<Segment value={id} {icon} class="flex-1">
					{label}
				</Segment>
			{/each}
		</SegmentedControl>
		{#if pull.versions.length}
			<!-- PR Commits -->
			{#if !narrow.current || tab === "commits"}
				<Card padding="small" class="space-y-xs {tab === 'commits' ? '' : 'max-sm:hidden'}">
					<div class="max-sm:hidden">
						<PullCommitListHeader
							versions={pull.versions}
							{commits}
							{versionRange}
							bind:showChangeIds
							oncommitVersions={confirmVersions}
							actions={commitActions}
						/>
					</div>
					<div class="flex flex-col gap-sm sm:hidden">
						<div class="flex gap-xs">
							{@render commitActions()}
							<Button
								icon={FileDiff}
								iconSide="left"
								class="flex-1"
								onclick={() => (versionSheetOpen = true)}
							>
								{versionLabel}
								<ChevronDown class="size-3.5" aria-hidden="true" />
							</Button>
						</div>
						<Separator />
					</div>
					<ErrorAlert label={resubmit.error} />
					<PullCommitList
						{commits}
						bind:showChangeIds
						selection={isInterdiff
							? {
									mode: "change",
									changeId: view.mode === "interdiff" ? view.changeId : "",
									onselect: confirmChangeId
								}
							: {
									mode: "range",
									range: commitRange,
									whole: commitWhole,
									oncommit: confirmCommits
								}}
					/>
				</Card>
			{/if}
			<PullVersionSheet
				bind:open={versionSheetOpen}
				versions={pull.versions}
				{comments}
				range={versionRange}
				oncommit={confirmVersions}
			/>
		{:else if !narrow.current || tab === "commits"}
			<Card padding="small" class="space-y-xs {tab === 'commits' ? '' : 'max-sm:hidden'}">
				<p class="text-foreground-subtle">
					This pull request has no versions submitted yet.
				</p>
				{#if isAuthor && pullState === "open" && sourceBranch}
					<p class="text-foreground-subtle">
						Submit from
						<span class="typography-monospace-regular">{sourceBranch}</span>
						to attach one.
					</p>
					<Button
						icon={IterationCcw}
						title="Submit a pull request"
						disabled={!canResubmit || resubmit.loading}
						loading={resubmit.loading}
						onclick={() => resubmit.run()}
					>
						Submit
					</Button>
				{/if}
				<ErrorAlert label={resubmit.error} />
			</Card>
		{/if}
		<!-- PR Diff -->
		{#if pull.versions.length && (!narrow.current || tab === "files")}
			<div class={[tab !== "files" && "max-sm:hidden"]}>
				<DiffView
					deps={diffDeps}
					diff={diff.data}
					error={diff.error}
					loading={diff.loading}
					{patchUrl}
					{patch}
					bind:this={diffView}
				/>
			</div>
		{/if}
	</div>
	{#if discussionOpen || narrow.current}
		<div
			class="flex shrink-0"
			transition:revealWidth={{ duration: panelDuration, easing: railEasing }}
		>
			<div class="flex shrink-0 px-2xs pt-11.25 max-sm:hidden">
				<div class="sticky top-0 flex h-screen">
					<ResizeHandle
						bind:width={discussionWidth}
						min={DISCUSSION_MIN_WIDTH}
						max={DISCUSSION_MAX_WIDTH}
						resetTo={DISCUSSION_WIDTH}
						side="after"
						aria-label="Resize discussion panel"
						class="*:opacity-0 hover:*:opacity-100 data-resizing:*:opacity-100"
					/>
				</div>
			</div>
			<!-- discussion sidebar -->
			{#if !narrow.current || tab === "comments"}
				<div
					class={[
						"relative shrink-0 pt-11.25 max-sm:w-full! max-sm:pt-0",
						tab !== "comments" && "max-sm:hidden"
					]}
					style:width="{discussionWidth}px"
				>
					<aside
						class="flex h-full min-h-screen flex-col items-stretch rounded-tl-md border-t border-l border-border-default bg-background-default text-foreground-default max-sm:min-h-0 max-sm:rounded-md max-sm:border"
					>
						<div
							class="sticky top-0 flex h-screen flex-col max-sm:static max-sm:h-auto"
						>
							<header class="h-11 border-b border-border-default max-sm:hidden">
								<div class="flex h-full items-center justify-between px-xs">
									<h2
										class="flex items-center gap-xs px-sm typography-paragraph-regular"
									>
										<MessagesSquare
											class="size-3.5 shrink-0"
											aria-hidden="true"
										/>
										Comments
									</h2>
									<Button
										variant="ghost"
										icon={PanelRightClose}
										onclick={() => (discussionOpen = false)}
									/>
								</div>
							</header>

							<div class="min-h-0 flex-1 overflow-y-auto max-sm:overflow-visible">
								<PullDiscussion
									markup={data.markup}
									currentVersion={view.version}
									versions={pull.versions}
									{comments}
									{commits}
									filter={view.mode === "diff" ? inCommitRange : undefined}
									knot={data.repo.knot ? knot : undefined}
									onUpdateComment={updateComment}
								/>
								<div
									aria-hidden="true"
									class="max-sm:hidden"
									style:height="{formHeight}px"
								></div>
								<div
									aria-hidden="true"
									class="sm:hidden"
									{@attach watchDiscussionEnd}
								></div>
							</div>
						</div>
					</aside>
				</div>
			{/if}
		</div>
	{/if}
	<!-- action form -->
	<div
		bind:clientHeight={formHeight}
		style:width="{discussionWidth}px"
		style:transition-duration="{panelDuration}ms"
		style:transition-timing-function={RAIL_EASING}
		inert={!discussionOpen && !narrow.current}
		class={[
			"fixed right-0 bottom-0 z-30 space-y-xs border-l border-border-default bg-background-default px-xs pb-xs sm:transition-[translate,visibility]",
			"max-sm:left-0 max-sm:w-full! max-sm:rounded-t-xl max-sm:border-x max-sm:border-t max-sm:pt-xs max-sm:pb-[calc(env(safe-area-inset-bottom)+var(--spacing-xs))]",
			!discussionOpen && "sm:invisible sm:translate-x-full"
		]}
	>
		{#if tab === "comments" && comments.length > JUMP_MIN_COMMENTS && !atDiscussionEnd}
			<Button
				icon={ArrowDown}
				class="absolute bottom-full left-1/2 mb-xs -translate-x-1/2 shadow-regular sm:hidden"
				onclick={jumpToBottom}
			>
				Jump to bottom
			</Button>
		{/if}
		{#if isInterdiff}
			<Tag
				icon={ChevronsLeftRightEllipsis}
				color="highlight"
				class="w-full justify-center rounded-sm p-2xs sm:hidden"
			>
				Interdiff #{versionRange.start} → #{versionRange.end}
			</Tag>
		{/if}
		{#if conflicts.length}
			<details
				class="conflicts group flex flex-col overflow-hidden rounded-md border border-border-default bg-background-default"
				style:--rail-duration="{CROSSFADE_DURATION}ms"
				style:--rail-easing={CROSSFADE_EASING}
			>
				<summary
					class="order-1 flex cursor-pointer flex-row items-center justify-between bg-background-warning-subtle p-xs font-medium text-foreground-warning select-none hover:bg-background-warning-subtle-hover"
				>
					<span class="flex flex-row items-center gap-xs px-3xs">
						<ChevronUp
							class="size-3.5 transition-transform duration-150 group-open:rotate-180"
						/>
						<TriangleAlert class="size-4 sm:hidden" aria-hidden="true" />
						<span class="sm:hidden">Merge conflicts detected</span>
						<span data-testid="conflictsSummary" class="max-sm:hidden">Conflicts</span>
					</span>
					<span class="typography-paragraph-regular font-normal"
						>{conflicts.length}
						{plural(conflicts.length, "file", "files")}</span
					>
				</summary>
				<div class="min-h-0 overflow-hidden">
					<div
						bind:clientHeight={conflictsPreviewHeight}
						class={["h-fit", allConflictsShown && "overflow-auto"]}
						style={allConflictsShown && conflictsPreviewHeight
							? `max-height: ${conflictsPreviewHeight}px`
							: ""}
					>
						<div class="flex flex-col gap-xs py-xs">
							{#each shownConflicts as conflict (conflict.filename)}
								{@const anchor = conflictAnchor(conflict.filename)}
								{#if anchor}
									<!-- eslint-disable svelte/no-navigation-without-resolve -->
									<a
										data-testid="conflictedFile"
										data-filename={conflict.filename}
										href={anchor}
										onclick={(event) =>
											jumpToConflict(event, conflict.filename, anchor)}
										class="block w-max min-w-full cursor-pointer px-xs typography-monospace-small whitespace-nowrap hover:underline"
										title={conflict.filename}
									>
										{conflict.filename}
									</a>
									<!-- eslint-enable svelte/no-navigation-without-resolve -->
								{:else}
									<span
										data-testid="conflictedFile"
										data-filename={conflict.filename}
										class="block w-max min-w-full px-xs typography-monospace-small whitespace-nowrap"
										title={conflict.filename}
									>
										{conflict.filename}
									</span>
								{/if}
							{/each}
							{#if hiddenConflictCount > 0}
								<div class="w-full flex-1 px-xs">
									<Button
										variant="ghost"
										size="small"
										onclick={() => (allConflictsShown = true)}
										class="w-full"
										icon={ArrowDown}
									>
										Load {hiddenConflictCount} more {plural(
											hiddenConflictCount,
											"conflict",
											"conflicts"
										)}
									</Button>
								</div>
							{/if}
						</div>
					</div>
					<div class="border-t border-border-default"></div>
				</div>
			</details>
		{/if}
		{#if isInterdiff || conflicts.length}
			<Separator class="sm:hidden" />
		{/if}

		<!-- off because the knot refuses commit embeds -->
		<PullReviewCommentForm
			{currentCommit}
			allowPinToCommit={false}
			onsubmit={insertComment}
			disabled={!auth.currentUser}
		/>

		<PullActions
			pullState={pull.state}
			conflicted={check.data?.isConflicted ?? false}
			canChangeState={isAuthor || canPush}
			canMerge={canPush && !!head}
			{canDeleteBranch}
			branch={sourceBranch}
			onChangeState={setStatus.run}
			onMerge={() => doMerge.run()}
			onDeleteBranch={deleteSourceBranch.run}
			loading={setStatus.loading || doMerge.loading || deleteSourceBranch.loading}
			error={setStatus.error ?? doMerge.error ?? deleteSourceBranch.error}
		/>
	</div>
</div>

<style>
	@media (width < 40rem) {
		:global(body) {
			padding-bottom: var(--pull-dock, 0px);
		}
	}

	.conflicts::details-content {
		display: grid;
		grid-template-rows: 0fr;
		overflow: clip;
		transition:
			grid-template-rows var(--rail-duration) var(--rail-easing),
			content-visibility var(--rail-duration) allow-discrete;
	}

	.conflicts[open]::details-content {
		grid-template-rows: 1fr;
	}

	@media (prefers-reduced-motion: reduce) {
		.conflicts::details-content {
			transition: none;
		}
	}
</style>
