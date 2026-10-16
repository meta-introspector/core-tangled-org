<script lang="ts">
	import { page } from "$app/state";
	import { getAuth } from "#lib/auth.svelte.ts";
	import TimelineView from "#lib/components/timeline/TimelineView.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import type { PageData } from "./$types";

	let { data }: { data: PageData } = $props();

	const auth = getAuth();
	const signedIn = $derived(Boolean(auth.currentUser));
	const followingOnly = $derived(page.url.searchParams.get("following") === "true");

	const webAppJsonLd = {
		"@context": "https://schema.org",
		"@type": "WebApplication",
		name: "Tangled",
		url: "https://tangled.org",
		applicationCategory: "DeveloperApplication",
		operatingSystem: "All",
		description: "Next-generation social coding platform built on AT Protocol."
	};

	const faqJsonLd = {
		"@context": "https://schema.org",
		"@type": "FAQPage",
		mainEntity: [
			{
				"@type": "Question",
				name: "What is Tangled?",
				acceptedAnswer: {
					"@type": "Answer",
					text: "Tangled is a new social-enabled Git collaboration platform, built on top of the AT Protocol."
				}
			},
			{
				"@type": "Question",
				name: "How is Tangled different from GitHub?",
				acceptedAnswer: {
					"@type": "Answer",
					text: "Tangled is a hackable, federated forge that is fully open-source and self-hostable, featuring Jujutsu-based stacked pull requests, round-based immutable reviews, and pluggable microVM CI runners."
				}
			},
			{
				"@type": "Question",
				name: "What is a knot?",
				acceptedAnswer: {
					"@type": "Answer",
					text: "Knots are lightweight, headless servers that enable users to host Git repositories with ease. Knots are designed for either single or multi-tenant use, which is perfect for self-hosting on a Raspberry Pi at home, or larger community servers. By default, Tangled provides managed knots where you can host your repositories for free."
				}
			},
			{
				"@type": "Question",
				name: "What is a spindle?",
				acceptedAnswer: {
					"@type": "Answer",
					text: "Spindle is Tangled's CI runner. When you push code or open a pull request, the spindle picks up the CI event, spins up a microVM execution environment, and runs your defined workflow steps. You can switch out the execution environment to use containers or execute directly on your bare host."
				}
			}
		]
	};
</script>

<Meta
	title="Tangled · Tightly-knit social coding"
	description="Tangled is a new social-enabled Git collaboration platform, built on top of the AT Protocol."
	canonical="https://tangled.org"
	jsonLd={[webAppJsonLd, faqJsonLd]}
/>

{#if signedIn}
	<TimelineView
		feed={data.feed}
		trending={data.trending}
		followingOnly={followingOnly && signedIn}
		{signedIn}
		basePath="/"
	/>
{:else}
	{@const { default: MarketingHome } = await import("#lib/components/home/MarketingHome.svelte")}
	<MarketingHome />
{/if}
