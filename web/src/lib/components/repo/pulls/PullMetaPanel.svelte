<script lang="ts">
	import { routePath } from "$lib/routes";
	import ArrowUpRight from "$icon/arrow-up-right";
	import Ban from "$icon/ban";
	import Bell from "$icon/bell";
	import BellOff from "$icon/bell-off";
	import Check from "$icon/check";
	import CircleDot from "$icon/circle-dot";
	import Copy from "$icon/copy";
	import GitMerge from "$icon/git-merge";
	import GitPullRequest from "$icon/git-pull-request";
	import GitPullRequestClosed from "$icon/git-pull-request-closed";
	import Avatar from "$lib/components/ui/Avatar.svelte";

	export interface Backlink {
		kind: "issues" | "pulls";
		state: "open" | "closed" | "merged";
		repo: string;
		subjectId: string;
		title: string;
	}

	interface Props {
		// the at-uri of the pull. this is the only block that always has content
		uri: string;
		repoFullName: string;
		// each block hides itself until its data exists
		participants?: { did: string; handle: string }[];
		subscribed?: boolean;
		canSubscribe?: boolean;
		backlinks?: Backlink[];
	}

	let {
		uri,
		repoFullName,
		participants,
		subscribed = false,
		canSubscribe = false,
		backlinks
	}: Props = $props();

	const shown = $derived((participants ?? []).slice(0, 5));
	const overflow = $derived(Math.max((participants?.length ?? 0) - 5, 0));
	// the appview puts the five avatars in a stack, from the back to the front
	const zIndex = ["z-50", "z-40", "z-30", "z-20", "z-10"];

	const backlinkIcon = (link: Backlink) =>
		link.state === "closed"
			? {
					icon: link.kind === "issues" ? Ban : GitPullRequestClosed,
					tone: "text-foreground-subtle"
				}
			: link.kind === "issues"
				? { icon: CircleDot, tone: "text-foreground-success" }
				: link.state === "merged"
					? { icon: GitMerge, tone: "text-foreground-info" }
					: { icon: GitPullRequest, tone: "text-foreground-success" };

	let copied = $state(false);
	const copy = async () => {
		await navigator.clipboard.writeText(uri);
		copied = true;
		setTimeout(() => (copied = false), 1000);
	};

	// todo: no part of this loads yet. the participants, the subscription state and the
	//       backlinks each need their own bobbin query
</script>

{#if participants && participants.length > 0}
	<div class="px-2 md:px-0">
		<div class="flex items-center py-1 typography-paragraph-small">
			<span class="font-bold text-foreground-subtle capitalize">Participants</span>
			<span class="ml-1 rounded-sm bg-background-inset px-1">{participants.length}</span>
		</div>
		<div class="inline-flex items-center -space-x-3">
			{#each shown as person, index (person.did)}
				<a href={routePath(`/${person.handle}`)} class="{zIndex[index]} no-underline">
					<Avatar handle={person.handle} did={person.did} size="full" class="size-8" />
				</a>
			{/each}
			{#if overflow > 0}
				<span class="pl-4 typography-paragraph-small">+{overflow}</span>
			{/if}
		</div>
	</div>
{/if}

{#if canSubscribe}
	<div id="pull-subscribe-btn">
		<button
			type="button"
			class="group flex cursor-pointer items-center gap-1.5 typography-paragraph-small transition-colors {subscribed
				? 'text-foreground-muted hover:text-foreground-default'
				: 'text-foreground-subtle hover:text-foreground-muted'}"
		>
			{#if subscribed}
				<Bell class="size-4" aria-hidden="true" />
				<span>Subscribed</span>
			{:else}
				<BellOff class="size-4" aria-hidden="true" />
				<span>Subscribe</span>
			{/if}
		</button>
	</div>
{/if}

{#if backlinks && backlinks.length > 0}
	<div class="px-2 md:px-0">
		<div>
			<span class="py-1 typography-paragraph-small font-bold text-foreground-subtle">
				Referenced by
			</span>
		</div>
		<ul>
			{#each backlinks as link (`${link.repo}/${link.kind}/${link.subjectId}`)}
				{@const badge = backlinkIcon(link)}
				<li>
					<div class="flex flex-col">
						<div class="flex items-center gap-2">
							<span class={badge.tone}>
								<badge.icon class="size-3" aria-hidden="true" />
							</span>
							<a
								href={routePath(`/${link.repo}/${link.kind}/${link.subjectId}`)}
								class="line-clamp-1 typography-paragraph-small no-underline hover:underline"
							>
								<span class="text-foreground-subtle">#{link.subjectId}</span>
								{link.title}
							</a>
						</div>
						{#if link.repo !== repoFullName}
							<div>
								<span>
									on <a
										href={routePath(`/${link.repo}`)}
										class="no-underline hover:underline"
									>
										{link.repo}
									</a>
								</span>
							</div>
						{/if}
					</div>
				</li>
			{/each}
		</ul>
	</div>
{/if}

<div id="at-uri-panel" class="px-2 md:px-0">
	<div class="flex items-center justify-between gap-2">
		<span class="py-1 typography-paragraph-small font-bold text-foreground-subtle capitalize">
			AT URI
		</span>
		<div class="flex items-center gap-2">
			<button
				type="button"
				class="cursor-pointer text-foreground-subtle hover:text-foreground-muted"
				title="Copy to clipboard"
				aria-label="Copy to clipboard"
				onclick={copy}
			>
				{#if copied}
					<Check class="size-4" aria-hidden="true" />
				{:else}
					<Copy class="size-4" aria-hidden="true" />
				{/if}
			</button>
			<a
				href="https://pdsls.dev/{uri}"
				class="text-foreground-subtle hover:text-foreground-muted"
				title="View in PDSls"
				aria-label="View in PDSls"
			>
				<ArrowUpRight class="size-4" aria-hidden="true" />
			</a>
		</div>
	</div>
	<span
		class="block max-w-full cursor-pointer overflow-x-auto typography-monospace-small font-mono whitespace-nowrap select-all"
		title={uri}
		data-aturi={uri}
	>
		{uri}
	</span>
</div>
