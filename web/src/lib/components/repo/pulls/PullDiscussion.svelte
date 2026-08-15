<script lang="ts">
	import { onMount } from "svelte";
	import { routePath } from "$lib/routes";
	import Check from "$icon/check";
	import ChevronDown from "$icon/chevron-down";
	import ChevronUp from "$icon/chevron-up";
	import CircleChevronUp from "$icon/circle-chevron-up";
	import CirclePlus from "$icon/circle-plus";
	import Diff from "$icon/diff";
	import FileWarning from "$icon/file-warning";
	import LoaderCircle from "$icon/loader-circle";
	import MessageSquare from "$icon/message-square";
	import TriangleAlert from "$icon/triangle-alert";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import TimeAgo from "$lib/components/ui/TimeAgo.svelte";
	import PullActions, { type PullActionsState } from "./PullActions.svelte";
	import PullComment from "./PullComment.svelte";
	import PullStatePill, { type PullStatePillVariants } from "./PullStatePill.svelte";
	import type { PullState } from "$lib/api/records";
	import type { ResolvedPathname } from "$app/types";
	import type { CommentView, ThreadInput } from "$lib/components/comment/comments";
	import type { MarkupContext } from "$lib/markup";
	import { formatCount } from "$lib/format";

	interface PullVersion {
		base: string;
		head: string;
		createdAt?: string;
		comments?: CommentView[];
	}

	interface Props {
		state: PullStatePillVariants["state"];
		versions: PullVersion[];
		authorHandle: string;
		authorDid: string;
		subjectUri: string;
		subjectCid?: string;
		activeVersion: number;
		versionHref: (version: number) => ResolvedPathname;
		markup: MarkupContext;
		actions?: PullActionsState;
		onstatechange?: (state: PullState) => void;
		onsubmitted?: (round: number, submitted: ThreadInput) => void;
		onedited?: (edited: ThreadInput) => void;
		ondeleted?: (uri: string) => void;
		open?: boolean;
		onclose?: () => void;
	}

	let {
		state: pullState,
		versions,
		authorHandle,
		authorDid,
		subjectUri,
		subjectCid,
		activeVersion,
		versionHref,
		markup,
		actions,
		onstatechange,
		onsubmitted,
		onedited,
		ondeleted,
		open = $bindable(true),
		onclose
	}: Props = $props();

	const accents = {
		open: "*:border-border-success",
		// TODO: merged state color
		merged: "*:border-background-info-emphasis",
		closed: "*:border-border-strong"
	};
	const accent = $derived(accents[pullState ?? "open"]);

	const latest = $derived(versions.length - 1);
	const comments = $derived(versions.reduce((total, v) => total + (v.comments?.length ?? 0), 0));
	const plural = (n: number, noun: string) => `${formatCount(n)} ${noun}${n === 1 ? "" : "s"}`;
	const profileHref = (handle: string) => routePath(`/${handle}`);

	const isConflicted = $derived((actions?.mergeCheck?.conflicts?.length ?? 0) > 0);
	const needsWorkflowApproval = $derived(
		pullState === "open" &&
			actions?.isForkBased === true &&
			actions?.hasPipeline !== true &&
			(actions?.spindle ?? "") !== ""
	);
	const changedWorkflows = $derived(actions?.changedWorkflows ?? []);

	let desktop = $state(true);
	onMount(() => {
		const query = window.matchMedia("(min-width: 1024px)");
		const sync = () => {
			desktop = query.matches;
			open = query.matches;
		};
		sync();
		query.addEventListener("change", sync);
		return () => query.removeEventListener("change", sync);
	});
</script>

<details
	id="bottom-sheet"
	bind:open
	ontoggle={(e) => {
		// the appview has the same guard on desktop: the summary cannot collapse the column
		if (desktop && !e.currentTarget.open) open = true;
	}}
	class="group/history flex flex-col {accent}"
>
	<summary
		class="relative z-20 flex list-none items-center justify-between rounded-t-2xl border-x-4 border-t-4 py-2 pr-4 pl-3 group-open/history:bg-transparent lg:pointer-events-none lg:h-12 lg:border-0 lg:bg-transparent lg:px-1"
	>
		<div class="flex items-center gap-2">
			<span class="lg:hidden"><PullStatePill state={pullState} /></span>
			<h2 class="typography-heading-4">History</h2>
		</div>
		<div class="flex items-center gap-2 typography-paragraph-small">
			<span>{plural(versions.length, "version")}</span>
			<span class="select-none before:content-['·']"></span>
			<span>{plural(comments, "comment")}</span>
			<span class="pointer-events-auto hidden lg:inline-flex">
				<Button
					type="button"
					size="small"
					variant="ghost"
					icon={MessageSquare}
					title="Toggle discussion panel"
					onclick={onclose}
				/>
			</span>
			<span class="lg:hidden">
				{#if open}
					<ChevronDown class="inline size-4" aria-hidden="true" />
				{:else}
					<ChevronUp class="inline size-4" aria-hidden="true" />
				{/if}
			</span>
		</div>
	</summary>

	<div
		class="max-h-[calc(100vh-3rem-0.5rem)] space-y-4 overflow-y-auto border-x-4 px-1 pb-32 lg:border-0 lg:px-0"
	>
		{#each versions as version, index (index)}
			{@const active = index === activeVersion}
			{@const versionComments = version.comments ?? []}
			<div
				id="version-{index}"
				class="w-full overflow-clip rounded-sm bg-background-subtle shadow-xs"
			>
				<header class="sticky top-0 z-20 bg-background-canvas">
					<div
						class="flex gap-2 rounded-t-sm border-x border-t border-border-default pt-2 pr-2 pb-4 pl-4 lg:pl-6 {active
							? 'bg-background-info-subtle'
							: 'bg-background-default'}"
					>
						<div class="shrink-0 pt-2">
							<a href={profileHref(authorHandle)} class="no-underline">
								<Avatar
									handle={authorHandle}
									did={authorDid}
									size="full"
									class="size-8"
								/>
							</a>
						</div>
						<div class="flex min-w-0 flex-1 flex-col gap-1">
							<div class="mb-1 flex items-center justify-between gap-2">
								<span
									class="inline-flex items-center gap-2 pt-2 typography-paragraph-small {active
										? 'text-foreground-muted'
										: 'text-foreground-subtle'}"
								>
									<a
										href={profileHref(authorHandle)}
										class="no-underline hover:underline"
									>
										{authorHandle}
									</a>
									submitted
									<span
										class="rounded-sm border px-2 py-0.5 typography-monospace-small {active
											? 'border-border-focus bg-background-info-subtle text-foreground-info'
											: 'border-border-default bg-background-inset text-foreground-default'}"
									>
										#{index}
									</span>
									<span class="select-none before:content-['·']"></span>
									<a
										href={versionHref(index)}
										class="no-underline hover:underline"
									>
										{#if version.createdAt}
											<TimeAgo value={version.createdAt} />
										{/if}
									</a>
								</span>
								<Button
									size="small"
									variant="ghost"
									icon={Diff}
									href={versionHref(index)}>Diff</Button
								>
							</div>

							<!--
								the appview puts the merge check into this banner in a separate
								request, after `/<version>/_/actions` answers
							-->
							{#if index === latest}
								<div id="mergecheck-banner" class="flex flex-col gap-2">
									{#if needsWorkflowApproval}
										{#if changedWorkflows.length > 0}
											<details class="group/ci">
												<summary
													class="flex cursor-pointer list-none items-center gap-2"
												>
													<TriangleAlert
														class="size-4 text-foreground-warning"
														aria-hidden="true"
													/>
													<span
														class="font-medium text-foreground-warning"
													>
														Workflow files changed
													</span>
													<div
														class="typography-paragraph-small text-foreground-subtle"
													>
														<span class="inline group-open/ci:hidden"
															>Expand</span
														>
														<span class="hidden group-open/ci:inline"
															>Collapse</span
														>
													</div>
												</summary>
												<ul class="mt-2 space-y-1 overflow-x-auto">
													{#each changedWorkflows as file (file)}
														<li
															class="flex items-center whitespace-nowrap"
														>
															<FileWarning
																class="mr-1.5 inline-flex size-4 shrink-0 text-foreground-warning"
																aria-hidden="true"
															/>
															<span class="font-mono">{file}</span>
														</li>
													{/each}
												</ul>
											</details>
										{:else}
											<div
												class="flex items-center gap-2 text-foreground-warning"
											>
												<TriangleAlert class="size-4" aria-hidden="true" />
												<span class="font-medium"
													>Workflow needs approval</span
												>
											</div>
										{/if}
									{/if}

									{#if pullState === "open"}
										{#if !actions?.mergeCheck}
											<div
												class="flex items-center gap-2 typography-paragraph-small text-foreground-subtle"
											>
												<LoaderCircle
													class="size-4 animate-spin"
													aria-hidden="true"
												/>
												<span>Checking mergeability…</span>
											</div>
										{:else if actions.mergeCheck.error}
											<div
												class="flex items-center gap-2 text-foreground-danger"
											>
												<TriangleAlert class="size-4" aria-hidden="true" />
												<span class="font-medium"
													>{actions.mergeCheck.error}</span
												>
											</div>
										{:else if isConflicted}
											<details class="group/conflict">
												<summary
													class="flex cursor-pointer list-none items-center justify-between"
												>
													<div
														class="flex items-center gap-2 text-foreground-danger"
													>
														<TriangleAlert
															class="size-4"
															aria-hidden="true"
														/>
														<span class="font-medium"
															>Merge conflicts detected</span
														>
														<div
															class="typography-paragraph-small text-foreground-subtle"
														>
															<span
																class="inline group-open/conflict:hidden"
																>Expand</span
															>
															<span
																class="hidden group-open/conflict:inline"
																>Collapse</span
															>
														</div>
													</div>
												</summary>
												<ul class="mt-2 space-y-1 overflow-x-auto">
													{#each actions.mergeCheck.conflicts ?? [] as conflict (conflict.filename ?? conflict.reason)}
														<li
															class="flex items-center whitespace-nowrap"
														>
															<FileWarning
																class="mr-1.5 inline-flex size-4 shrink-0 text-foreground-danger"
																aria-hidden="true"
															/>
															{#if conflict.filename}
																<span class="font-mono"
																	>{conflict.filename}</span
																>
															{:else}
																<span>{conflict.reason}</span>
															{/if}
														</li>
													{/each}
												</ul>
											</details>
										{:else}
											<div
												class="flex items-center gap-2 text-foreground-success"
											>
												<Check class="size-4" aria-hidden="true" />
												<span class="font-medium"
													>No conflicts, ready to merge</span
												>
											</div>
										{/if}
									{/if}
								</div>
							{/if}
						</div>
					</div>
				</header>

				<details
					open={active || versionComments.length === 0}
					class="group/comments group/collapse relative rounded-b-sm border-x border-b border-border-default pl-8 lg:pl-10"
				>
					<summary class="cursor-pointer list-none">
						<div
							class="collapse-trigger absolute inset-y-0 left-2 hidden w-12 items-center justify-center transition-colors group-open/comments:flex lg:w-16"
							aria-hidden="true"
						>
							<div
								class="absolute inset-y-0 left-1/2 w-0.5 -translate-x-1/2 bg-border-default transition-colors group-has-[.collapse-trigger:hover]/collapse:bg-border-strong"
							></div>
						</div>
						{#if versionComments.length > 0}
							<div
								class="group/summary relative block py-4 group-open/comments:hidden"
							>
								<div
									class="absolute inset-y-0 -left-8 flex w-16 items-center justify-center transition-colors"
									aria-hidden="true"
								>
									<div
										class="absolute inset-y-0 left-1/2 h-1/3 w-0.5 -translate-x-1/2 bg-border-default transition-colors group-hover/summary:bg-border-strong"
									></div>
								</div>
								<span
									class="relative -ml-2 flex items-center gap-2 typography-paragraph-small text-foreground-subtle transition-colors group-hover/summary:text-foreground-muted"
								>
									<CirclePlus class="size-4" aria-hidden="true" />
									Expand {plural(versionComments.length, "comment")}
								</span>
							</div>
						{/if}
					</summary>

					<!-- todo: the loader does not group comments by version yet, so these are fixtures -->
					<div id="pull-comments-{index}">
						{#each versionComments as comment (comment.uri)}
							<PullComment
								{comment}
								{subjectUri}
								{subjectCid}
								{markup}
								{onedited}
								{ondeleted}
							/>
						{/each}
					</div>

					{#if versionComments.length > 0}
						<button
							type="button"
							class="collapse-trigger relative mt-4 -ml-2 flex cursor-pointer items-center gap-2 pb-4 typography-paragraph-small text-foreground-subtle transition-colors group-has-[.collapse-trigger:hover]/collapse:text-foreground-muted"
							onclick={(e) => {
								const details = e.currentTarget.closest("details");
								if (details) details.open = false;
							}}
						>
							<span class="bg-background-subtle">
								<CircleChevronUp class="size-4" aria-hidden="true" />
							</span>
							Collapse {plural(versionComments.length, "comment")}
						</button>
					{/if}

					<div class="relative -ml-8 rounded-b-sm bg-background-subtle lg:-ml-10">
						<PullActions
							roundIdx={index}
							latest={index === latest}
							state={pullState}
							{markup}
							{actions}
							{subjectUri}
							{subjectCid}
							{onstatechange}
							{onsubmitted}
						/>
					</div>
				</details>
			</div>
		{/each}
	</div>
</details>
