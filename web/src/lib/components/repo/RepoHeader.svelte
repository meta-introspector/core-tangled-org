<script lang="ts">
	import { resolve } from "$app/paths";
	import GitFork from "$icon/git-fork";
	import Globe from "$icon/globe";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup from "$lib/components/ui/ButtonGroup.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import Pending from "$lib/components/ui/Pending.svelte";
	import Bones from "$lib/components/ui/Bones.svelte";
	import bonesLoadingprimitivesCount from "$lib/bones/bones-loadingprimitives--count.bones.json";
	import StarButton from "$lib/components/repo/StarButton.svelte";
	import type { RepoCounts, RepoInfo, RepoSource } from "$lib/components/repo/types";
	import SubscribeButton from "$lib/components/repo/SubscribeButton.svelte";
	import { formatCount } from "$lib/format";
	interface Props {
		repo: RepoInfo;
		counts: RepoCounts | Promise<RepoCounts>;
		viewerStarRkey?: string | null | Promise<string | null>;
		source?: RepoSource | null | Promise<RepoSource | null>;
	}

	let { repo, counts, viewerStarRkey, source }: Props = $props();

	const base = $derived(`/${repo.ownerHandle}/${repo.name}`);
	const trimScheme = (url: string) => url.replace(/^https?:\/\//, "").replace(/\/$/, "");
	const topics = $derived([...new Set(repo.topics ?? [])]);
</script>

{#snippet repoActions(className: string)}
	<div class={className}>
		<StarButton
			repoDid={repo.repoDid ?? ""}
			repoOwnerHandle={repo.ownerHandle}
			repoName={repo.name}
			initialCount={counts}
			initialRkey={viewerStarRkey}
		/>
		<ButtonGroup class="flex-1">
			<Button
				href={resolve(`${base}/fork` as "/")}
				variant="default"
				size="small"
				insetShadow={true}
				icon={GitFork}
				class="flex-1"
			>
				Fork
			</Button>
			<Button
				href={resolve(`${base}/forks` as "/")}
				variant="ghost"
				size="small"
				title="Forked by"
			>
				{#if typeof counts === "object" && counts !== null && "then" in counts}
					<Pending>
						{#snippet skeleton()}
							<Bones
								capture={bonesLoadingprimitivesCount}
								class="inline-block w-8 align-middle"
							/>
						{/snippet}
						{formatCount((await counts).forks)}
					</Pending>
				{:else}
					{formatCount(counts.forks)}
				{/if}
			</Button>
		</ButtonGroup>
		<SubscribeButton repoDid={repo.repoDid ?? ""} />
	</div>
{/snippet}

<section class="mb-2 px-4 py-2">
	<div class="mb-2 flex flex-col items-start justify-between gap-4 sm:flex-row">
		<div class="flex min-w-0 flex-col gap-2">
			<div class="flex flex-wrap items-center gap-2 typography-paragraph-large font-normal">
				<a
					href={resolve(`/${repo.ownerHandle}` as "/")}
					class="flex items-center gap-2 text-foreground-default no-underline hover:underline"
				>
					<Avatar did={repo.ownerDid} handle={repo.ownerHandle} size="large" />
					{repo.ownerHandle}
				</a>
				<span class="text-foreground-subtle select-none">/</span>
				<a
					href={resolve(`/${repo.ownerHandle}/${repo.name}` as "/")}
					class="font-bold text-foreground-default no-underline hover:underline"
				>
					{repo.name}
				</a>
			</div>
		</div>

		{@render repoActions("hidden shrink-0 items-start gap-2 sm:flex")}
	</div>

	<div
		class="flex h-5 items-center gap-x-4 overflow-x-auto overflow-y-hidden typography-paragraph-small whitespace-nowrap text-foreground-muted"
	>
		{#if repo.description}
			<span class="shrink-0">{repo.description}</span>
		{:else}
			<span class="shrink-0 italic">This repository has no description</span>
		{/if}

		<Pending>
			{@const resolvedSource = await (source ?? repo.source)}
			{#if resolvedSource}
				<span class="flex shrink-0 items-center gap-1">
					<GitFork class="size-3 shrink-0" aria-hidden="true" />
					<span>forked from</span>
					<a
						href={resolve(
							`/${resolvedSource.ownerHandle}/${resolvedSource.name}` as "/"
						)}
						class="underline"
					>
						{resolvedSource.ownerHandle}/{resolvedSource.name}
					</a>
				</span>
			{/if}
		</Pending>

		{#if repo.website}
			<span class="flex shrink-0 items-center gap-1">
				<Globe class="size-4 shrink-0" aria-hidden="true" />
				<a href={repo.website} rel="external ugc nofollow noopener noreferrer"
					>{trimScheme(repo.website)}</a
				>
			</span>
		{/if}

		{#if topics.length}
			<div class="flex shrink-0 items-center gap-1">
				{#each topics as topic (topic)}
					<Tag color="gray">{topic}</Tag>
				{/each}
			</div>
		{/if}
	</div>

	{@render repoActions("mt-2 flex flex-wrap items-start justify-end gap-2 sm:hidden")}
</section>
