<script lang="ts">
	import { dev } from "$app/environment";
	import { page } from "$app/state";
	import { LANGUAGE_COLORS, LANGUAGE_COLOR_FALLBACK } from "$lib/components/repo/languageColors";
	import PinnedRepositories from "$lib/components/profile/PinnedRepositories.svelte";
	import ColorBall from "$lib/components/ui/ColorBall.svelte";
	import Tag from "$lib/components/ui/Tag.svelte";
	import type { RepoCardData } from "$lib/components/profile/types";
	import OrganizationOnboardingBanner from "$lib/components/profile/organization/OrganizationOnboardingBanner.svelte";
	import {
		organizationLanguages,
		organizationOnboardingComplete,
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
	{#if !organizationOnboardingComplete}
		<OrganizationOnboardingBanner {handle} class="md:col-span-2" />
	{/if}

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

	<div class="md:col-span-2">
		<PinnedRepositories {repositories} {handle} href={repositoriesHref} />
	</div>
</div>
