<script lang="ts">
	import { resolve } from "$app/paths";
	import { dev } from "$app/environment";
	import { page } from "$app/state";
	import ArrowRight from "$icon/arrow-right";
	import RepoCard from "$lib/components/repo/RepoCard.svelte";
	import { LANGUAGE_COLORS, LANGUAGE_COLOR_FALLBACK } from "$lib/components/repo/languageColors";
	import ColorBall from "$lib/components/ui/ColorBall.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import EmptyState from "$lib/components/ui/EmptyState.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import type { RepoCardData } from "$lib/components/profile/types";
	import {
		organizationLanguages,
		organizationRepoStats,
		organizationTopics
	} from "$lib/components/profile/organization/mock";

	interface Props {
		pinned: RepoCardData[];
		handle: string;
	}

	let { pinned, handle }: Props = $props();

	const repositories = $derived(
		pinned.slice(0, 4).map((repo) => ({
			...repo,
			language: undefined,
			forks: undefined,
			...organizationRepoStats
		}))
	);
	const repositoriesHref = $derived(
		`/${handle}?${new URLSearchParams({
			tab: "repos",
			...(dev && page.url.searchParams.get("preview") === "organization"
				? { preview: "organization" }
				: {})
		})}`
	);
</script>

<div class="grid gap-x-4 gap-y-6 p-4 md:grid-cols-2">
	<section class="space-y-2">
		<h2 class="px-2 typography-paragraph-regular font-medium">Languages</h2>
		<div class="flex flex-wrap gap-2">
			{#each organizationLanguages as language (language)}
				<Tag size="large">
					<ColorBall
						color={LANGUAGE_COLORS[language] ?? LANGUAGE_COLOR_FALLBACK}
						class="size-2"
					/>
					{language}
				</Tag>
			{/each}
		</div>
	</section>

	<section class="space-y-2">
		<h2 class="px-2 typography-paragraph-regular font-medium">Topics</h2>
		<div class="flex flex-wrap gap-2">
			{#each organizationTopics as topic (topic)}
				<Tag size="large">{topic}</Tag>
			{/each}
		</div>
	</section>

	<section class="space-y-2 md:col-span-2">
		<h2 class="px-2 typography-paragraph-regular font-medium">Pinned repositories</h2>
		{#if repositories.length > 0}
			<div class="grid gap-2 md:grid-cols-2">
				{#each repositories as repo (repo.repoDid || repo.rkey || repo.name)}
					<RepoCard {repo} starButton={false} showOwner={false} />
				{/each}
			</div>
			<div class="flex justify-end pt-2">
				<Button
					variant="ghost"
					href={resolve(repositoriesHref as "/")}
					icon={ArrowRight}
					iconSide="right"
				>
					View all repositories
				</Button>
			</div>
		{:else}
			<EmptyState message="No pinned repositories." />
		{/if}
	</section>
</div>
