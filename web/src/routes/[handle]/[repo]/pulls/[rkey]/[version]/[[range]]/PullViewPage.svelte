<script lang="ts">
	import InlineMarkdown from "#lib/components/ui/InlineMarkdown.svelte";
	import { browser } from "$app/env";
	import { tick, untrack } from "svelte";
	import { on } from "svelte/events";
	import { MediaQuery } from "svelte/reactivity";
	import { prefersReducedMotion } from "svelte/motion";
	import Meta from "#lib/components/seo/Meta.svelte";
	import PageTitle from "#lib/components/seo/PageTitle.svelte";
	import { pullCard } from "#lib/seo/og.ts";
	import { afterNavigate, beforeNavigate, goto, type NavigationTarget } from "$app/navigation";
	import { page } from "$app/state";
	import { resolve } from "$app/paths";
	import ChevronUp from "$icon/chevron-up";
	import ChevronDown from "$icon/chevron-down";
	import FileDiff from "$icon/file-diff";
	import Layers from "$icon/layers";
	import TriangleAlert from "$icon/triangle-alert";
	import ArrowDown from "$icon/arrow-down";
	import IterationCcw from "$icon/iteration-ccw";
	import PanelRightClose from "$icon/panel-right-close";
	import PanelTop from "$icon/panel-top";
	import MessagesSquare from "$icon/messages-square";
	import { awaitDeletedRecord, awaitIndexedOrSaved } from "#lib/api/awaitRecord.ts";
	import { ClientResponseError, createBobbinClient } from "#lib/api/client.ts";
	import { httpStatusFor } from "#lib/api/load.ts";
	import { readTargetFor } from "#lib/api/knot.ts";
	import type { $input as MergeCommitInput } from "#lib/api/lexicons/types/org/tangled/temp/git/mergeCommit.ts";
	import { ensureEntitySubscription } from "#lib/api/graph.ts";
	import { ifPublic } from "#lib/api/public.ts";
	import type { MarkdownMention } from "#lib/api/markupMentions.ts";
	import { createComment, editComment, eraseComment } from "#lib/api/comment.ts";
	import { liveCommitStatuses } from "#lib/api/liveCommitStatuses.svelte.ts";
	import { approvePipeline } from "#lib/api/pipelineActions.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import { statusCounts } from "#lib/components/repo/pipelines/pipeline.ts";
	import { createPatch, deleteBranch, mergeCommit } from "#lib/api/pull.ts";
	import { INVALID_HANDLE } from "#lib/api/identity.ts";
	import {
		editTicket,
		eraseTicket,
		setTicketAssignees,
		setTicketState
	} from "#lib/api/ticket.ts";
	import { gitTarget, hasGit } from "#lib/api/gitclient.ts";
	import { repoBranches } from "#lib/api/repoIndex.ts";
	import { getPatchStream } from "#lib/api/patchStream.ts";
	import { cobTarget, knotFor, resolveRepoByRepoDid, resolveRepoKnot } from "#lib/api/repo.ts";
	import { rkeyFromUri } from "#lib/api/uri.ts";
	import {
		loadDiff,
		type RepoDiff,
		type RepoDiffDeps,
		type RepoDiffSpec
	} from "#lib/api/repoDiff.ts";
	import { fileAnchor } from "#lib/components/repo/fileAnchor.svelte.ts";
	import { versionSegment, type PullView as PullRouteView } from "#lib/api/pullRoute.ts";
	import type { SelectedLineRange } from "@pierre/diffs";
	import { showDiffStyle, urlDiffStyle } from "#lib/components/repo/diffStyle.svelte.ts";
	import { diffLineSpan, lineNumbers } from "#lib/components/repo/lineAnchor.ts";
	import { inlineCode, markdownLink } from "#lib/components/ui/markdownFormat.ts";
	import { formatPatchUrl, getMergeBase, getRef, mergeCheck } from "#lib/api/knotmirror.ts";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import ResizeHandle from "#lib/components/ui/ResizeHandle.svelte";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { getNotifications } from "#lib/notifications.svelte.ts";
	import RepoTabs from "#lib/components/repo/RepoTabs.svelte";
	import Ticket from "#lib/components/repo/tickets/Ticket.svelte";
	import type { Person, PullSource } from "#lib/components/repo/tickets/TicketInfoBar.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import { NO_ACCESS } from "#lib/api/access.ts";
	import SignupPrompt from "#lib/components/ui/SignupPrompt.svelte";
	import { isHandle, type Did } from "@atcute/lexicons/syntax";
	import { cobRefOf, PDS, readFresh, StaleEditError } from "#lib/api/cob.ts";
	import type { Blob } from "@atcute/lexicons/interfaces";
	import StaleReload from "#lib/components/ui/StaleReload.svelte";
	import type { TicketState } from "#lib/api/records.ts";
	import { atUriOf, didOf, gitOidOf } from "#lib/api/syntax.ts";
	import { uploadPending, type PendingImage } from "#lib/api/markupBlobs.ts";
	import OlderComments from "#lib/components/comment/OlderComments.svelte";
	import type { CommentPage, CommentView } from "#lib/components/comment/comments.ts";
	import RotateCcw from "$icon/rotate-ccw";
	import Button, { buttonIcon } from "#lib/components/ui/Button.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import ListFilter from "$icon/list-filter";
	import Segment from "#lib/components/ui/Segment.svelte";
	import SegmentedControl from "#lib/components/ui/SegmentedControl.svelte";
	import EntitySubscribeButton from "#lib/components/repo/EntitySubscribeButton.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import DiffView from "#lib/components/repo/DiffView.svelte";
	import PullDiscussion from "#lib/components/repo/pulls/PullDiscussion.svelte";
	import { setMentionPeople } from "#lib/components/ui/mentionPeople.ts";
	import PullReviewCommentForm, {
		type CommentFormApi
	} from "#lib/components/repo/pulls/PullReviewCommentForm.svelte";
	import type { Range } from "#lib/components/ui/RangeSelector.svelte";
	import PullActions from "#lib/components/repo/pulls/PullActions.svelte";
	import Modal from "#lib/components/ui/Modal.svelte";
	import GitMerge from "$icon/git-merge";
	import MergeCompose from "#lib/components/repo/pulls/MergeCompose.svelte";
	import { MergeDraft } from "#lib/components/repo/pulls/mergeDraft.svelte.ts";
	import {
		DISCUSSION_MAX_WIDTH,
		DISCUSSION_MIN_WIDTH,
		DISCUSSION_WIDTH,
		saveDiscussionWidth
	} from "#lib/components/repo/pulls/discussionWidth.ts";
	import {
		saveDiscussionOpen,
		saveStickyBar,
		saveTreeOpen
	} from "#lib/components/repo/pulls/pullPanels.ts";
	import TicketStatePill from "#lib/components/repo/tickets/TicketStatePill.svelte";
	import DropdownToggle from "#lib/components/ui/DropdownToggle.svelte";
	import TicketMoreMenu from "#lib/components/repo/tickets/TicketMoreMenu.svelte";
	import {
		explainMirrorBehind,
		isMirrorBehind,
		mirrorWait,
		retryWhileMirrorBehind
	} from "#lib/components/repo/pulls/mirrorBehind.ts";
	import PullApproveCi from "#lib/components/repo/pulls/PullApproveCi.svelte";
	import PullCommitListHeader from "#lib/components/repo/pulls/PullCommitListHeader.svelte";
	import PullCommitList from "#lib/components/repo/pulls/PullCommitList.svelte";
	import {
		selectAll,
		selectsAll,
		type PullCommitSelection
	} from "#lib/components/repo/pulls/pullCommitSelection.ts";
	import PullVersionSheet from "#lib/components/repo/pulls/PullVersionSheet.svelte";
	import SubjectLabelPanel from "#lib/components/repo/SubjectLabelPanel.svelte";
	import type { PageData } from "./$types";
	import {
		CROSSFADE_DURATION,
		CROSSFADE_EASING,
		RAIL_DURATION,
		railEasing
	} from "#lib/motion/spring.ts";
	import { revealWidth } from "#lib/motion/reveal.ts";
	import { plural } from "#lib/format.ts";
	import { preferredDiffFold } from "#lib/components/repo/diffFold.svelte.ts";

	type PullViewData = PageData &
		Exclude<Awaited<PageData["page"]>, { redirectTo: string }> & {
			view: PullRouteView;
			uri: string;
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
	const notifiedByDefault = $derived(isAuthor || auth.currentDid === data.repo.ownerDid);
	const isForkBased = $derived(!!pull.source && pull.source.repo !== data.repo.repoDid);
	const sourceRepoPath = createLoad(async () => {
		const source = pull.source;
		if (!source) return undefined;
		if (!isForkBased) return `/${data.repo.ownerHandle}/${data.repo.name}`;
		const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
		const location = await resolveRepoByRepoDid(ctx, source.repo);
		return location ? `/${location.owner}/${location.name}` : undefined;
	});
	// the branch tip lives outside the record, so it has to be resolved live
	const sourceHead = createLoad(async () => {
		const source = pull.source;
		if (!source) return undefined;
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		const branch = await getRef(bobbin, {
			repo: source.repo,
			ref: `refs/heads/${source.branch}`
		}).catch(() => undefined);
		return branch?.oid;
	});
	const source = $derived<PullSource | undefined>(
		pull.source
			? {
					kind: "branch",
					branch: isForkBased
						? `${pull.sourceFork ?? "deleted fork"}:${pull.source.branch}`
						: pull.source.branch,
					href:
						sourceHead.data && sourceRepoPath.data
							? resolve(
									`${sourceRepoPath.data}/tree/${encodeURIComponent(pull.source.branch)}` as "/"
								)
							: undefined
				}
			: pull.versions.length > 0
				? { kind: "patch" }
				: undefined
	);

	const viewerAccess = $derived(await data.viewerAccess);
	const access = $derived(auth.currentDid ? viewerAccess : NO_ACCESS);
	const canPush = $derived(access.canPush);
	const canAdminister = $derived(access.canAdminister);
	const labels = $derived(await data.labels);
	const ogStat = $derived(await data.ogStat);
	const hasLabels = $derived(
		labels.definitions.some((definition) => labels.applied[definition.uri]?.length)
	);

	const pullState = $derived(pull.state);
	const head = $derived(pull.versions.at(-1)?.head);

	const entityUri = $derived(pull.uri);
	const subscription = $derived(ifPublic({ uri: entityUri, private: data.repo.private }));

	$effect(() => {
		void notifications.markEntityVisited(entityUri);
	});

	const fetchTargetRef = () => {
		const repo = data.repo.repoDid;
		if (!repo) return null;
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		return getRef(bobbin, { repo, ref: `refs/heads/${pull.targetBranch}` });
	};
	// the merge check and the target branch link share one lookup
	let targetRef = $derived(fetchTargetRef());

	let mirrorBehind = $state(false);
	let checkRun = 0;
	// leaving the page stops a pending retry
	$effect(() => () => void checkRun++);
	const check = createLoad(async () => {
		const run = ++checkRun;
		if (pullState !== "open" || !targetRef || !head) {
			mirrorBehind = false;
			return undefined;
		}
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		const target = await targetRef;
		const result = await retryWhileMirrorBehind(
			() =>
				mergeCheck(bobbin, {
					targetRepo: data.repo.repoDid as Did,
					targetCommit: target.oid,
					sourceRepo: (pull.versions.at(-1)?.repo ?? data.repo.repoDid) as Did,
					sourceCommit: head
				}),
			{
				onBehind: () => (mirrorBehind = true),
				stopped: () => run !== checkRun
			}
		);
		if (run === checkRun) mirrorBehind = false;
		return result;
	});
	const waitingForMirror = $derived(mirrorWait(check, mirrorBehind));

	const CONFLICT_PREVIEW_COUNT = 10;

	let allConflictsShown = $state(false);
	let conflictsPreviewHeight = $state<number | undefined>(undefined);

	// knotmirror lists one entry per conflict class, so a filename can repeat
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

	// overlays local edits and older pages onto data.comments across commit range reloads
	let local = $state<{
		pull: string;
		older: CommentView[];
		cursor?: string | null;
		added: CommentView[];
		changed: Record<string, CommentView | null>;
	}>({ pull: "", older: [], added: [], changed: {} });
	const ownLocal = () => {
		if (local.pull !== data.uri) local = { pull: data.uri, older: [], added: [], changed: {} };
		return local;
	};
	const loadedOlder = (page: CommentPage) => {
		const mine = ownLocal();
		mine.older = [...page.inputs.map(({ comment }) => comment), ...mine.older];
		mine.cursor = page.cursor;
	};
	const comments = $derived.by((): CommentView[] => {
		const mine = local.pull === data.uri ? local : undefined;
		const all = [...(mine?.older ?? []), ...(data.comments ?? []), ...(mine?.added ?? [])];
		return all.flatMap((one, at) => {
			if (all.findIndex((other) => other.uri === one.uri) !== at) return [];
			const change = mine?.changed[one.uri];
			return change === null ? [] : [change ?? one];
		});
	});
	const olderCursor = $derived(
		local.pull === data.uri && local.cursor !== undefined ? local.cursor : data.commentsCursor
	);
	let commits = $derived(data.commits);
	const pipelineStatuses = liveCommitStatuses(() => {
		const shas = [
			...pull.versions.map((version) => version.head),
			...commits.map((commit) => commit.hash)
		];
		return Promise.resolve(data.repo).then((repo) => ({ repo, shas }));
	});

	const participants = $derived.by(() => {
		const people: { did: string; handle?: string }[] = [pull.author];
		for (const comment of comments) {
			if (people.some((person) => person.did === comment.authorDid)) continue;
			people.push({ did: comment.authorDid, handle: comment.authorHandle });
		}
		return people;
	});

	const targetBranches = createLoad(async () => {
		if (!browser || auth.currentDid !== data.pull.author.did) return [];
		const repo = await data.repo;
		if (!hasGit(repo)) return [];
		return repoBranches(gitTarget(data.publicConfig, repo, globalThis.fetch));
	});

	const targetBranchLives = createLoad(async () => {
		if (!browser || !targetRef) return false;
		try {
			await targetRef;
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

	// the commit rows are newest first, so row 0 is the newest commit, and a range covers its
	// rows inclusively -- the diff runs from the parent of the bottom row to the top row
	const rowOf = (hash: string) => {
		const row = commits.findIndex((commit) => commit.hash === hash);
		return row !== -1 ? row : undefined;
	};

	// hold the committed range until navigation lands
	let stagedRange = $state<Range | null>(null);
	$effect(() => {
		// `stagedRange` is written but never read here, so this can't retrigger itself
		void data.view;
		stagedRange = null;
	});

	const commitRange = $derived<Range>(
		stagedRange ??
			(view.mode === "diff"
				? { start: rowOf(view.head) ?? 0, end: (rowOf(view.base) ?? commits.length) - 1 }
				: { start: 0, end: commits.length - 1 }) // interdiff doesn't use commitRange
	);

	const commitWhole = $derived(commitRange.start === 0 && commitRange.end === commits.length - 1);

	// the commits the discussion is narrowed to
	const selected = $derived(
		view.mode === "diff"
			? commits.slice(commitRange.start, commitRange.end + 1)
			: view.changeId
				? commits.filter((commit) => commit.changeId === view.changeId)
				: commits
	);

	// both reset whenever the selection changes
	let hideGeneral = $derived(!(view.mode === "diff" && commitWhole));
	let showOtherCommits = $derived.by(() => {
		void selected;
		return false;
	});

	// resolving a range against the commit list is arithmetic, so this never leaves the page
	const inPage = { reset: false };

	const confirmVersions = ({ start, end }: Range) => {
		void goto(href(start === end ? `${start}` : `${start}..${end}`), inPage);
	};

	const confirmCommits = ({ start, end }: Range) => {
		stagedRange = { start, end };
		const head = short(commits[start]?.hash ?? commits[0]?.hash ?? "");
		// the oldest commit's parent is the version's base, which the route names as `base`
		const parent = commits[end + 1]?.hash;
		const base = parent ? short(parent) : "base";
		const whole = start === 0 && end === commits.length - 1;
		void goto(href(view.version, whole ? undefined : `${base}..${head}`), inPage);
	};

	const confirmChangeId = (changeId: string) => {
		void goto(
			href(`${versionRange.start}..${versionRange.end}`, changeId || undefined),
			inPage
		);
	};

	const commitSelection = $derived<PullCommitSelection>(
		isInterdiff
			? {
					mode: "change",
					changeId: view.mode === "interdiff" ? view.changeId : "",
					onselect: confirmChangeId
				}
			: { mode: "range", range: commitRange, oncommit: confirmCommits }
	);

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
					repo: data.repo.repoDid as Did,
					version: { base: view.base, head: view.head, repo: view.repo }
				}
			: {
					kind: "interdiff",
					repo: data.repo.repoDid as Did,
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
			{
				uri: data.repo.uri,
				repoDid: (view.mode === "diff" ? view.repo : view.to.repo) ?? data.repo.repoDid
			},
			globalThis.fetch
		)
	});

	const diff = createLoad(async () =>
		data.commitsFailed ? undefined : loadDiff(diffDeps, diffSpec)
	);

	// Interdiff left trees exist only in mirror memory; format-patch requires a ref.
	// One commit only, see PatchStream.
	const patchUrl = $derived(
		!data.commitsFailed &&
			diffSpec.kind === "diff" &&
			commitRange.end === commitRange.start &&
			data.repo.repoDid
			? formatPatchUrl(diffDeps.git.ctx.serviceUrl, {
					repo: (diffSpec.version.repo ?? data.repo.repoDid) as Did,
					from: diffSpec.version.base,
					to: diffSpec.version.head
				})
			: undefined
	);
	// Lookup rather than effect to avoid an undefined frame triggering duplicate fetches.
	const patch = $derived(
		browser && patchUrl && untrack(preferredDiffFold) === "expanded"
			? getPatchStream(patchUrl)
			: undefined
	);

	// a reload keeps the last diff on screen until the next one lands. its patch stays
	// with it, so the old files never take text from the new version
	type HeldDiff = { diff: RepoDiff; patch: typeof patch; patchUrl: typeof patchUrl };
	const liveDiff = $derived<HeldDiff | undefined>(
		diff.data && { diff: diff.data, patch, patchUrl }
	);
	let held = $state<(HeldDiff & { uri: string }) | null>(null);
	$effect(() => {
		if (liveDiff) held = { ...liveDiff, uri: untrack(() => pull.uri) };
	});
	const shownDiff = $derived(
		liveDiff ?? (diff.loading && held?.uri === pull.uri ? held : undefined)
	);

	let diffView = $state<{ jumpToFile: (path: string) => number | undefined }>();

	const switchesView = (from: NavigationTarget | null, to: NavigationTarget | null) =>
		from?.params?.version !== to?.params?.version || from?.params?.range !== to?.params?.range;
	const SCROLL_KEYS = new Set([" ", "ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End"]);
	let heldScroll: number | undefined;
	let releaseScroll = () => {};
	const holdScroll = (top: number) => {
		const land = () => window.scrollTo({ top, behavior: "instant" });
		land();
		const observer = new ResizeObserver(land);
		observer.observe(document.body);
		const release = () => releaseScroll();
		const options = { capture: true, passive: true };
		const offs = [
			on(window, "wheel", release, options),
			on(window, "touchmove", release, options),
			on(
				window,
				"pointerdown",
				(event) => event.target === document.documentElement && release(),
				options
			),
			on(window, "keydown", (event) => SCROLL_KEYS.has(event.key) && release(), options)
		];
		releaseScroll = () => {
			observer.disconnect();
			for (const off of offs) off();
			releaseScroll = () => {};
		};
	};
	$effect(() => () => releaseScroll());
	beforeNavigate(({ from, to, type }) => {
		releaseScroll();
		heldScroll =
			to && type !== "popstate" && switchesView(from, to) ? window.scrollY : undefined;
	});
	afterNavigate(() => {
		const top = heldScroll;
		heldScroll = undefined;
		if (top !== undefined) holdScroll(top);
	});
	const conflictAnchor = (filename: string) =>
		diff.data?.files.some((file) => file.name === filename) ? fileAnchor(filename) : undefined;

	const jumpToConflict = (event: MouseEvent, filename: string, anchor: string) => {
		if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) return;
		event.preventDefault();
		// a hash on the page we are already on: nothing to resolve, nothing to load
		// eslint-disable-next-line svelte/no-navigation-without-resolve
		goto(anchor, { shallow: true, replace: true, state: page.state });
		tab = "files";
		void tick().then(() => diffView?.jumpToFile(filename));
	};

	type CommentFormSlot = "sidebar" | "dock";
	const commentForms = $state<Partial<Record<CommentFormSlot, CommentFormApi>>>({});

	const quoteLines = async (path: string, range: SelectedLineRange) => {
		const permalink = new URL(
			`${href(versionSegment(view), page.params.range)}${fileAnchor(path, range)}`,
			page.url.origin
		);
		const label = inlineCode(`${path}:${lineNumbers(diffLineSpan(range))}`);
		if (!narrow.current) discussionOpen = true;
		await tick();
		commentForms[narrow.current ? "dock" : "sidebar"]?.insert(
			markdownLink(label, permalink.href)
		);
	};

	let discussionOpen = $state(untrack(() => data.panels.discussionOpen));
	let treeOpen = $state(untrack(() => data.panels.treeOpen));

	const setDiscussionOpen = (open: boolean) => {
		discussionOpen = open;
		saveDiscussionOpen(open);
	};

	let stickyBar = $state(untrack(() => data.panels.stickyBar));
	const setStickyBar = (shown: boolean) => {
		stickyBar = shown;
		saveStickyBar(shown);
	};

	const BAR_HEIGHT = 36;
	let actionsOut = $state(false);
	const watchActions = (node: HTMLElement) => {
		const observer = new IntersectionObserver(
			([entry]) => (actionsOut = !entry.isIntersecting),
			{
				rootMargin: `-${BAR_HEIGHT}px 0px 1000000px 0px`
			}
		);
		observer.observe(node);
		return () => {
			observer.disconnect();
			actionsOut = false;
		};
	};

	const setTreeOpen = (open: boolean) => {
		treeOpen = open;
		saveTreeOpen(open);
	};
	let discussionWidth = $state(untrack(() => data.discussionWidth));

	const setDiscussionWidth = (width: number) => {
		discussionWidth = width;
		saveDiscussionWidth(width);
	};
	let formHeight = $state(0);

	const narrow = new MediaQuery("width < 40rem");
	const barShown = $derived(stickyBar && actionsOut && !narrow.current);
	const barOffset = $derived(barShown ? BAR_HEIGHT : 0);
	const panelDuration = $derived(prefersReducedMotion.current ? 0 : RAIL_DURATION);
	const tabs = [
		{ id: "comments", label: "Comments", icon: MessagesSquare },
		{ id: "commits", label: "Commits", icon: Layers },
		{ id: "files", label: "Files", icon: FileDiff }
	] as const;
	let tab = $state<(typeof tabs)[number]["id"]>("comments");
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
	// at the top of the page the panel starts below the header, so a full screen of it runs
	// past the fold and takes the actions with it. it fills only what is visible instead
	const fitToViewport = (panel: HTMLElement) => {
		const aside = panel.parentElement;
		if (!aside) return;
		let frame = 0;
		const fit = () => {
			frame = 0;
			const top = Math.max(aside.getBoundingClientRect().top, 0);
			panel.style.height = `${window.innerHeight - top}px`;
		};
		const schedule = () => {
			if (!frame) frame = requestAnimationFrame(fit);
		};
		fit();
		const offScroll = on(window, "scroll", schedule, { passive: true });
		const offResize = on(window, "resize", schedule);
		const observer = new ResizeObserver(schedule);
		observer.observe(document.body);
		return () => {
			cancelAnimationFrame(frame);
			offScroll();
			offResize();
			observer.disconnect();
			panel.style.removeProperty("height");
		};
	};
	let ticketEditing = $state(false);
	let ticketDeleting = $state(false);
	let ticketTop = $state<HTMLElement>();
	const startEditing = () => {
		ticketEditing = true;
		ticketTop?.scrollIntoView({
			block: "start",
			behavior: prefersReducedMotion.current ? "instant" : "smooth"
		});
	};

	let merging = $state(false);
	const mergeMessage = $derived(
		pull.title
			? `Merge pull request #${pull.rkey}\n\n${pull.title}`
			: `Merge pull request #${pull.rkey}`
	);
	const mergeDraft = $derived(
		new MergeDraft(didOf(data.repo.repoDid ?? ""), mergeMessage, () => mergeBlockedReason)
	);
	const mergeBlockedReason = $derived(
		check.data?.isConflicted
			? "Conflicts with the target branch. Rebase and resubmit the pull request to merge."
			: waitingForMirror
				? "Available once this pull is prepared."
				: undefined
	);

	const jumpToBottom = () =>
		window.scrollTo({
			top: document.documentElement.scrollHeight,
			behavior: prefersReducedMotion.current ? "instant" : "smooth"
		});

	const knot = $derived(knotFor(data.repo.knot));
	const repoTarget = $derived(cobTarget(data.repo));
	const repoHome = $derived(data.repo.knot ? repoTarget : PDS);
	const pullUri = $derived(atUriOf(data.uri));

	const insertComment = async (
		body: string,
		mentions: MarkdownMention[],
		commit: string | undefined,
		pending: PendingImage[]
	) => {
		const agent = auth.agent;
		const user = auth.currentUser;
		if (!agent || !user) return;
		const blobs =
			pending.length && data.repo.repoDid
				? await uploadPending(
						agent,
						createBobbinClient({ serviceUrl: auth.bobbinUrl }),
						didOf(data.repo.repoDid),
						pending,
						body,
						repoHome
					)
				: [];
		const createdAt = new Date().toISOString();
		const embed =
			commit && data.repo.repoDid
				? { repo: didOf(data.repo.repoDid), commit: gitOidOf(commit) }
				: undefined;
		const saved = await createComment(agent, repoTarget, {
			subject: cobRefOf(pull),
			text: body,
			blobs,
			mentions,
			embed
		});
		const bobbinUrl = data.publicConfig?.bobbinUrl;
		const ctx = bobbinUrl ? createBobbinClient({ serviceUrl: bobbinUrl }) : undefined;
		if (ctx) await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		// ensure, not create: repeat commenting must not stack subscriptions
		const thread = ifPublic({ uri: data.uri, private: data.repo.private });
		if (ctx && thread) {
			ensureEntitySubscription(agent, ctx, user.did, thread).catch((err) => {
				console.error("Failed to auto-subscribe via PR comment:", err);
			});
		}
		ownLocal().added.push({
			uri: saved.uri,
			cid: saved.cid,
			rkey: rkeyFromUri(saved.uri),
			authorDid: user.did,
			authorHandle: user.handle,
			createdAt,
			embed,
			mentions: saved.value.body.mentions,
			body
		});
		if (commit) {
			commits = commits.map((row) =>
				row.hash === commit ? { ...row, commentCount: (row.commentCount ?? 0) + 1 } : row
			);
		}
	};

	const updateComment = async (edited: CommentView, blobs: Blob[]) => {
		const agent = auth.agent;
		const user = auth.currentUser;
		if (!agent || !user) return;
		const saved = await editComment(
			agent,
			repoTarget,
			cobRefOf(edited),
			edited.body,
			blobs,
			edited.mentions
		);
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		ownLocal().changed[edited.uri] = {
			...edited,
			cid: saved.cid,
			mentions: saved.value.body.mentions
		};
	};

	// comments live on the knot, so erasing goes through it whoever wrote the comment
	const removeComment = async (comment: CommentView) => {
		const agent = auth.agent;
		if (!agent) return;
		await eraseComment(agent, repoTarget, cobRefOf(comment));
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitDeletedRecord(ctx, atUriOf(comment.uri));
		}
		ownLocal().changed[comment.uri] = null;
	};

	const updatePull = async ({
		title,
		body,
		targetBranch,
		blobs,
		mentions
	}: {
		title: string;
		body: string;
		targetBranch?: string;
		blobs: Blob[];
		mentions: MarkdownMention[];
	}) => {
		const agent = auth.agent;
		if (!agent) return;
		const saved = await editTicket(agent, repoTarget, cobRefOf(pull), {
			title,
			body,
			targetBranch,
			blobs,
			mentions
		});
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		pull = {
			...pull,
			cid: saved.cid,
			title,
			body,
			mentions: saved.value.body?.mentions,
			targetBranch: targetBranch ?? pull.targetBranch
		};
	};

	const assignPull = async (people: Person[]) => {
		const agent = auth.agent;
		if (!agent) return;
		const saved = await setTicketAssignees(
			agent,
			repoTarget,
			cobRefOf(pull),
			people.flatMap((person) => (person.did ? [didOf(person.did)] : []))
		);
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		pull = {
			...pull,
			cid: saved.cid,
			assignees: people.flatMap((person) =>
				person.did
					? [
							{
								did: didOf(person.did),
								handle:
									person.handle && isHandle(person.handle)
										? person.handle
										: INVALID_HANDLE
							}
						]
					: []
			)
		};
	};

	const removePull = async () => {
		const agent = auth.agent;
		if (!agent) return;
		await eraseTicket(agent, repoTarget, cobRefOf(pull));
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitDeletedRecord(ctx, pullUri);
		}
		await goto(pullsBase);
	};

	const setStatus = createAction(async (state: TicketState) => {
		const agent = auth.agent;
		if (!agent) return;
		const saved = await setTicketState(agent, repoTarget, cobRefOf(pull), state);
		if (data.publicConfig?.bobbinUrl) {
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			await awaitIndexedOrSaved(ctx, { uri: saved.uri, cid: saved.cid });
		}
		pull = { ...pull, state, cid: saved.cid };
	});

	const doMerge = createAction(async (style: MergeCommitInput["style"]) => {
		const agent = auth.agent;
		const repoDid = data.repo instanceof Promise ? undefined : data.repo.repoDid;
		if (!agent || !head || !repoDid) return;
		const readKnot = await readTargetFor(
			data.publicConfig.bobbinUrl,
			didOf(repoDid),
			data.publicConfig.fosterKnotUrl
		);
		if (readKnot && readKnot !== knot)
			throw new Error("This repo's knot needs an upgrade, so the pull can't be merged yet.");
		// merges can't be undone, but this check and the merge are two calls, so it's still racy
		try {
			await readFresh(knot, cobRefOf(pull), agent);
		} catch (cause) {
			if (cause instanceof ClientResponseError && httpStatusFor(cause) === 404)
				throw new Error(
					"This repo's records are in-flight to the knot which is assumedly mid-upgrade. Please try again shortly!",
					{ cause }
				);
			throw cause;
		}
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		const target = await getRef(bobbin, {
			repo: repoDid,
			ref: `refs/heads/${pull.targetBranch}`
		});
		await mergeCommit(agent, data.publicConfig.bobbinUrl, data.repo.knot, {
			target: { repo: didOf(repoDid), branch: pull.targetBranch, commit: target.oid },
			source: { repo: didOf(repoDid), commit: head },
			style
		}).catch((cause: unknown) => {
			// a fresh target lookup reruns the check
			if (isMirrorBehind(cause)) targetRef = fetchTargetRef();
			throw explainMirrorBehind(cause);
		});
		await setStatus.run("completed");
	});

	const deleteSourceBranch = createAction(async () => {
		const agent = auth.agent;
		const source = pull.source;
		if (!agent || !source) return;
		const sourceKnot = await (async () => {
			if (!isForkBased) return data.repo.knot;
			const ctx = createBobbinClient({ serviceUrl: data.publicConfig.bobbinUrl });
			const knot = await resolveRepoKnot(ctx, didOf(source.repo));
			if (!knot) throw new Error("Could not find the source repository's knot.");
			return knot;
		})();
		await deleteBranch(agent, data.publicConfig.bobbinUrl, sourceKnot, {
			repo: source.repo,
			branch: source.branch
		});
		sourceHead.update(() => undefined);
	});

	// stays set after approving. the confirmation outlives the poll that sees the run start
	let approvedPipeline = $state<string>();
	const blockedPipeline = $derived.by(() => {
		const pipeline = head ? pipelineStatuses[head] : undefined;
		// the run is the latest round's. an older round can't vouch for it
		const latestRound = view.version === pull.versions.length - 1;
		if (!canPush || pullState !== "open" || !pipeline || !latestRound) return undefined;
		return statusCounts(pipeline).blocked > 0 || pipeline.id === approvedPipeline
			? pipeline
			: undefined;
	});
	// only the whole latest round says which workflow files the run would take from the pull
	const changedWorkflows = $derived(
		view.mode === "diff" && view.version === pull.versions.length - 1 && commitWhole
			? (diff.data?.files ?? [])
					.map((file) => file.name)
					.filter((name) => name.startsWith(".tangled/workflows/"))
			: []
	);
	const approveCi = async () => {
		const agent = auth.agent;
		const spindle = data.repo.spindle;
		const target = spindleTargetOf(data.repo);
		if (!agent) throw new Error("Sign in to approve CI.");
		if (!spindle || !target || !blockedPipeline)
			throw new Error("This pull has no blocked CI run.");
		await approvePipeline(agent, new URL(serviceUrlFor(spindle)), target, blockedPipeline.id);
		approvedPipeline = blockedPipeline.id;
	};

	const canResubmit = $derived(Boolean(sourceHead.data) && sourceHead.data !== head);
	// TODO(pre-1.0): better ACL here
	// the source only names a branch. one that moved past the pull isn't the pull's to delete
	const canDeleteBranch = $derived(
		Boolean(head) &&
			sourceHead.data === head &&
			(isForkBased ? isAuthor : canPush) &&
			pull.source?.branch !== pull.targetBranch &&
			(isForkBased || pull.source?.branch !== data.repo.git?.defaultBranch)
	);

	const resubmit = createAction(async () => {
		const agent = auth.agent;
		const oid = sourceHead.data;
		const source = pull.source;
		if (!agent || !oid || !source) return;
		const bobbin = createBobbinClient({
			serviceUrl: data.publicConfig.bobbinUrl,
			fetch: globalThis.fetch
		});
		const target = await getRef(bobbin, {
			repo: data.repo.repoDid ?? source.repo,
			ref: `refs/heads/${pull.targetBranch}`
		});
		const mergeBase = await getMergeBase(bobbin, {
			repos:
				isForkBased && data.repo.repoDid ? [source.repo, data.repo.repoDid] : [source.repo],
			base: target.oid,
			head: oid
		});
		const base = gitOidOf(mergeBase.commit);
		const saved = await createPatch(
			agent,
			repoTarget,
			pullUri,
			{ base, head: gitOidOf(oid) },
			{ repo: didOf(source.repo), branch: source.branch }
		);
		// the knot taking the patch is not enough, bobbin has to index it first
		await awaitIndexedOrSaved(bobbin, { uri: saved.uri, cid: saved.cid });
		pull = {
			...pull,
			versions: [
				...pull.versions,
				{
					uri: saved.uri,
					base,
					head: oid,
					repo: didOf(source.repo),
					createdAt: new Date().toISOString()
				}
			]
		};
		void syncPull();
	});

	// the new version is already on screen, so only the pull reloads behind it and the
	// page keeps its scroll and focus
	let resubmitNote = $state<string>();
	const syncPull = async () => {
		resubmitNote = undefined;
		try {
			await goto(href("latest"), { invalidate: [`tangled:pull:${pull.rkey}`], reset: false });
		} catch (cause) {
			resubmitNote = cause instanceof Error ? cause.message : String(cause);
		}
	};

	const pullTitle = $derived(pull.title || "Pull Request");
	const pullPageTitle = $derived(
		`${pullTitle} · Pull Request #${pull.rkey} · ${data.repo.ownerHandle}/${data.repo.name} · Tangled`
	);
	const pullDesc = $derived(
		pull.summary ||
			`Pull request #${pull.rkey} in ${data.repo.ownerHandle}/${data.repo.name} on Tangled.`
	);
</script>

{#if ifPublic(data.repo)}
	<Meta
		title={pullPageTitle}
		description={pullDesc}
		canonical={`https://tangled.org/${data.repo.ownerHandle}/${data.repo.name}/pulls/${pull.rkey}`}
		type="article"
		image={pullCard(data.repo, pull, data.commentCount, ogStat, data.publicConfig?.ogreUrl)}
	/>
{:else}
	<PageTitle title={pullPageTitle} />
{/if}

{#snippet labelTrail()}
	{#if canPush || hasLabels}
		<SubjectLabelPanel
			summarize
			subject={data.uri}
			subjectCid={pull.cid}
			isOwner={canAdminister}
			target={repoHome}
			{labels}
			listHref={pullsBase}
			settingsHref={`/${data.repo.ownerHandle}/${data.repo.name}/settings#labels`}
			canEdit={canPush}
			onwritten={(cid) => (pull = { ...pull, cid })}
		/>
	{/if}
	<div class="ml-auto flex flex-col items-end gap-xs max-sm:hidden" {@attach watchActions}>
		{@render pullActions()}
	</div>
{/snippet}

{#snippet pullActions(notices = true, size: "small" | "regular" = "regular")}
	<PullActions
		pullState={pull.state}
		{notices}
		{size}
		{waitingForMirror}
		canChangeState={isAuthor || canPush}
		canMerge={canPush && !!head && !(doMerge.cause instanceof StaleEditError)}
		{canDeleteBranch}
		branch={pull.source?.branch}
		draft={mergeDraft}
		onStartMerge={() => (merging = true)}
		onMerge={doMerge.run}
		onMarkMerged={() => setStatus.run("completed")}
		onChangeState={setStatus.run}
		onDeleteBranch={deleteSourceBranch.run}
		loading={setStatus.loading || doMerge.loading || deleteSourceBranch.loading}
		error={setStatus.error ?? doMerge.error ?? deleteSourceBranch.error}
	/>
	{#if notices}
		<StaleReload cause={setStatus.cause ?? doMerge.cause} />
	{/if}
{/snippet}

{#snippet pullMenuItems()}
	<DropdownToggle
		icon={PanelTop}
		class="max-sm:hidden"
		bind:checked={() => stickyBar, setStickyBar}
	>
		Show header when scrolling
	</DropdownToggle>
	{#if subscription}
		<EntitySubscribeButton
			entity={subscription}
			{notifiedByDefault}
			bobbinUrl={data.publicConfig?.bobbinUrl}
			variant="menuitem"
		/>
	{/if}
{/snippet}

{#snippet commitActions()}
	{#if isAuthor && pullState === "open" && pull.source && canResubmit}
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
	{#if blockedPipeline}
		<PullApproveCi {changedWorkflows} approve={approveCi} />
	{/if}
{/snippet}

{#snippet actionForm(slot: CommentFormSlot)}
	{#if tab === "comments" && comments.length > JUMP_MIN_COMMENTS && !atDiscussionEnd}
		<Button
			icon={ArrowDown}
			class="absolute bottom-full left-1/2 mb-xs -translate-x-1/2 shadow-regular sm:hidden"
			onclick={jumpToBottom}
		>
			Jump to bottom
		</Button>
	{/if}
	{#if conflicts.length}
		<div class="relative">
			<details
				class="conflicts group overflow-hidden rounded-md border border-border-default bg-background-default"
				style:--rail-duration="{CROSSFADE_DURATION}ms"
				style:--rail-easing={CROSSFADE_EASING}
			>
				<summary
					class="flex cursor-pointer flex-row items-center justify-between bg-background-warning-subtle p-xs font-medium text-foreground-warning select-none hover:bg-background-warning-subtle-hover"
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
				<div
					class="conflicts-panel absolute inset-x-0 bottom-full z-20 mb-2xs overflow-hidden rounded-md border border-border-default bg-background-default shadow-regular"
				>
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
					</div>
				</div>
			</details>
		</div>
	{/if}
	{#if isInterdiff || conflicts.length}
		<Separator class="sm:hidden" />
	{/if}

	{#if auth.currentUser}
		<PullReviewCommentForm
			bind:this={commentForms[slot]}
			{currentCommit}
			markup={data.markup}
			owner={data.repo.repoDid}
			onsubmit={insertComment}
			disabled={data.commentsFailed}
		/>
	{:else}
		<SignupPrompt />
	{/if}

	{#if slot === "dock"}
		{@render pullActions()}
	{/if}
{/snippet}

<div
	class="flex items-stretch gap-none max-sm:flex-col max-sm:px-2xs max-sm:[--dock-bottom:calc(var(--pull-dock)+var(--spacing-xs))]"
>
	<div class="min-w-0 flex-1 space-y-xs pt-md max-sm:pb-xs">
		{#if barShown}
			<div class="sticky top-0 z-30 mb-0 h-0">
				<div
					class={[
						"absolute top-0 -left-xs flex items-center gap-xs border-b border-border-default bg-background-default px-xs",
						discussionOpen ? "-right-2" : "-right-xs"
					]}
					style:height="{BAR_HEIGHT}px"
				>
					<TicketStatePill isPull state={pull.state} size="small" />
					<span class="min-w-0 truncate typography-paragraph-small">
						<InlineMarkdown text={pull.title} links={false} medium />
						<span class="typography-monospace-small text-foreground-muted"
							>#{pull.rkey}</span
						>
					</span>
					<div class="ml-auto flex shrink-0 items-center gap-xs">
						{@render pullActions(false, "small")}
						{#if !discussionOpen}
							<Button
								variant="ghost"
								size="small"
								icon={MessagesSquare}
								aria-label="Show comments"
								onclick={() => setDiscussionOpen(true)}
							/>
						{/if}
						<TicketMoreMenu
							subject={pull}
							privateRepo={data.repo.private}
							isPull
							size="small"
							canEdit={isAuthor}
							editing={ticketEditing}
							onedit={startEditing}
							canDelete={canPush}
							ondelete={() => (ticketDeleting = true)}
							menuItems={pullMenuItems}
						/>
					</div>
				</div>
			</div>
		{/if}
		<div bind:this={ticketTop}>
			<RepoTabs
				repo={data.repo}
				counts={data.counts}
				access={data.viewerAccess}
				active="pulls"
			/>
			<Card>
				<Ticket
					ticket={pull}
					markup={data.markup}
					target={repoHome}
					privateRepo={data.repo.private}
					{targetBranchHref}
					{source}
					branches={targetBranches.data?.map((branch) => branch.name)}
					defaultBranch={targetBranches.data?.find((branch) => branch.isDefault)?.name}
					assignees={pull.assignees}
					assigneeOptions={participants}
					canEditAssignee={canPush}
					onAssigneesChange={assignPull}
					onedit={updatePull}
					ondelete={removePull}
					canDelete={canPush}
					reactions={pull.reactions}
					reactionsAlwaysShow
					reactionsSummary="always"
					reactionsClass="ml-px"
					actionTrail={labelTrail}
					menuItems={pullMenuItems}
					bind:editing={ticketEditing}
					bind:deleteConfirmOpen={ticketDeleting}
				>
					{#snippet extraActions()}
						{#if !discussionOpen}
							<Button
								variant="ghost"
								icon={MessagesSquare}
								class="max-sm:hidden"
								aria-label="Show comments"
								onclick={() => setDiscussionOpen(true)}
							/>
						{/if}
					{/snippet}
				</Ticket>
			</Card>
		</div>
		{#if pull.state === "open"}
			<Modal bind:open={merging} title="Merge pull request" titleIcon={GitMerge} size="wider">
				<MergeCompose
					draft={mergeDraft}
					targetBranch={pull.targetBranch}
					pullId={pull.rkey}
					loading={setStatus.loading || doMerge.loading}
					error={setStatus.error ?? doMerge.error}
					onMerge={doMerge.run}
					onMarkMerged={() => setStatus.run("completed")}
					oncancel={() => (merging = false)}
				/>
			</Modal>
		{/if}
		<SegmentedControl bind:value={tab} label="Section" class="flex w-full sm:hidden">
			{#each tabs as { id, label, icon } (id)}
				<Segment value={id} {icon} class="flex-1">
					{label}
				</Segment>
			{/each}
		</SegmentedControl>
		{#if data.versionsFailed}
			{#if !narrow.current || tab === "commits"}
				<Card padding="small" class={tab === "commits" ? "" : "max-sm:hidden"}>
					<ErrorAlert label="Could not load versions." />
				</Card>
			{/if}
		{:else if pull.versions.length}
			{#if !narrow.current || tab === "commits"}
				<Card padding="small" class="space-y-xs {tab === 'commits' ? '' : 'max-sm:hidden'}">
					<div class="max-sm:hidden">
						<PullCommitListHeader
							versions={pull.versions}
							{commits}
							selection={commitSelection}
							{versionRange}
							oncommitVersions={confirmVersions}
							actions={commitActions}
						/>
					</div>
					<div class="flex flex-col gap-sm sm:hidden">
						<div class="flex gap-xs">
							{@render commitActions()}
							{#if !selectsAll(commitSelection, commits)}
								<Button
									icon={RotateCcw}
									onclick={() => selectAll(commitSelection, commits)}
								>
									Show all changes
								</Button>
							{/if}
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
					<ErrorAlert label={resubmit.error ?? resubmitNote} />
					{#if data.commitsFailed}
						<ErrorAlert label="Could not load commits." />
					{:else}
						<PullCommitList
							ownerHandle={data.repo.ownerHandle}
							repoName={data.repo.name}
							{commits}
							{pipelineStatuses}
							selection={commitSelection}
						/>
					{/if}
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
				{#if isAuthor && pullState === "open" && pull.source}
					<p class="text-foreground-subtle">
						Submit from
						<span class="typography-monospace-regular">{pull.source.branch}</span>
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
				<ErrorAlert label={resubmit.error ?? resubmitNote} />
			</Card>
		{/if}
		{#if !data.commitsFailed && pull.versions.length && (!narrow.current || tab === "files")}
			<div class={[tab !== "files" && "max-sm:hidden"]}>
				<DiffView
					deps={diffDeps}
					diff={shownDiff?.diff}
					error={diff.error}
					loading={diff.loading}
					patchUrl={shownDiff ? shownDiff.patchUrl : patchUrl}
					patch={shownDiff ? shownDiff.patch : patch}
					bind:treeOpen={() => treeOpen, setTreeOpen}
					stickyTop={barOffset}
					diffStyle={urlDiffStyle()}
					onDiffStyle={showDiffStyle}
					onQuoteLines={auth.currentUser && !data.commentsFailed ? quoteLines : undefined}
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
						bind:width={() => discussionWidth, setDiscussionWidth}
						min={DISCUSSION_MIN_WIDTH}
						max={DISCUSSION_MAX_WIDTH}
						resetTo={DISCUSSION_WIDTH}
						side="after"
						aria-label="Resize discussion panel"
						class="*:opacity-0 hover:*:opacity-100 data-resizing:*:opacity-100"
					/>
				</div>
			</div>
			{#if !narrow.current || tab === "comments"}
				<div
					class={[
						"relative shrink-0 pt-11.25 max-sm:w-full! max-sm:pt-0",
						tab !== "comments" && "max-sm:hidden"
					]}
					style:width={`${discussionWidth}px`}
				>
					<aside
						class="flex h-full min-h-screen flex-col items-stretch rounded-l-md border-y border-l border-border-default bg-background-default text-foreground-default max-sm:min-h-0 max-sm:rounded-md max-sm:border"
					>
						<div
							class="sticky top-0 flex h-screen flex-col max-sm:static max-sm:h-auto"
							{@attach !narrow.current && fitToViewport}
						>
							<header
								class="border-b border-border-default max-sm:hidden"
								style:height="{BAR_HEIGHT}px"
							>
								<div
									class="flex h-full items-center justify-between gap-2xs px-2xs"
								>
									<h2
										class="flex items-center gap-xs px-1.75 typography-paragraph-small"
									>
										<MessagesSquare
											class="size-3.5 shrink-0"
											aria-hidden="true"
										/>
										Comments
									</h2>
									<Dropdown
										variant="button"
										buttonVariant="ghost"
										square
										size="small"
										align="right"
										label="Filter comments"
										menuClass="w-80 p-md"
										class="ml-auto"
										triggerClass="hit-area-x-0.5 overflow-visible {hideGeneral ||
										showOtherCommits
											? 'bg-background-info-subtle text-foreground-info'
											: ''}"
									>
										{#snippet trigger()}
											<ListFilter
												class={buttonIcon({ size: "small" })}
												aria-hidden="true"
											/>
										{/snippet}
										<h3
											class="typography-paragraph-small font-medium text-foreground-default"
										>
											Filter comments
										</h3>
										<SettingsList class="mt-sm rounded-none border-0 p-none">
											<SettingsRow
												title="Hide general comments"
												description="Comments not pinned to any commit."
											>
												<Toggle
													bind:checked={hideGeneral}
													aria-label="Hide general comments"
												/>
											</SettingsRow>
											<SettingsRow
												title="Show comments on other commits"
												description="Comments pinned to commits outside the selected range."
											>
												<Toggle
													bind:checked={showOtherCommits}
													aria-label="Show comments on other commits"
												/>
											</SettingsRow>
										</SettingsList>
									</Dropdown>
									<Button
										variant="ghost"
										size="small"
										icon={PanelRightClose}
										class="hit-area-x-0.5 overflow-visible"
										aria-label="Hide comments"
										onclick={() => setDiscussionOpen(false)}
									/>
								</div>
							</header>

							<div
								class="min-h-0 flex-1 overflow-y-auto max-sm:overflow-visible sm:flex sm:flex-col-reverse"
							>
								<div aria-hidden="true" class="hidden sm:block sm:flex-1"></div>
								{#if data.commentsFailed}
									<ErrorAlert label="Could not load comments." class="m-xs" />
								{:else}
									<!-- keeps the button above PullDiscussion inside the flex-col-reverse scroller -->
									<div class="flex flex-col gap-xs">
										<div class="px-xs pt-xs not-has-[*]:hidden">
											<OlderComments
												subjectUri={data.uri}
												cursor={olderCursor}
												bobbinUrl={data.publicConfig?.bobbinUrl}
												onpage={loadedOlder}
											/>
										</div>
										<PullDiscussion
											ownerHandle={data.repo.ownerHandle}
											repoName={data.repo.name}
											markup={data.markup}
											currentVersion={view.version}
											versions={pull.versions}
											versionHref={(version) => href(version)}
											{pipelineStatuses}
											{comments}
											filter={{ selected, hideGeneral, showOtherCommits }}
											preferChangeId={view.mode === "interdiff"}
											target={repoHome}
											privateRepo={data.repo.private}
											onUpdateComment={updateComment}
											onDeleteComment={removeComment}
										/>
									</div>
								{/if}
								<div
									aria-hidden="true"
									class="sm:hidden"
									{@attach watchDiscussionEnd}
								></div>
							</div>
							<div class="space-y-xs px-xs pb-xs max-sm:hidden">
								{@render actionForm("sidebar")}
							</div>
						</div>
					</aside>
				</div>
			{/if}
		</div>
	{/if}
	<div
		bind:clientHeight={formHeight}
		class={[
			"fixed right-0 bottom-0 z-30 space-y-xs border-l border-border-default bg-background-default px-xs pb-xs sm:hidden",
			"max-sm:left-0 max-sm:w-full! max-sm:rounded-t-xl max-sm:border-x max-sm:border-t max-sm:pt-xs max-sm:pb-[calc(env(safe-area-inset-bottom)+var(--spacing-xs))]"
		]}
	>
		{@render actionForm("dock")}
	</div>
</div>

<style>
	@media (width < 40rem) {
		:global(body) {
			padding-bottom: var(--pull-dock, 0px);
		}
	}

	.conflicts::details-content {
		transition: content-visibility var(--rail-duration) allow-discrete;
	}

	.conflicts-panel {
		display: grid;
		grid-template-rows: 0fr;
		transition: grid-template-rows var(--rail-duration) var(--rail-easing);
	}

	.conflicts[open] .conflicts-panel {
		grid-template-rows: 1fr;

		@starting-style {
			grid-template-rows: 0fr;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.conflicts::details-content,
		.conflicts-panel {
			transition: none;
		}
	}
</style>
