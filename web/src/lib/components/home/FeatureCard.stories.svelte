<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import GitPullRequest from "$icon/git-pull-request";
	import FeatureCard, { type FeatureCardVariants } from "$lib/components/home/FeatureCard.svelte";

	const { Story } = defineMeta({
		title: "Home/FeatureCard",
		component: FeatureCard,
		tags: ["autodocs"],
		parameters: { layout: "padded" }
	});
</script>

{#snippet card(tone: FeatureCardVariants["tone"])}
	<FeatureCard {tone} icon={GitPullRequest} title="Pull requests, reimagined" href="#">
		<p>Break down large features into small, reviewable chunks.</p>
		{#snippet demo()}
			<span class="typography-paragraph-large opacity-60">demo stage</span>
		{/snippet}
	</FeatureCard>
{/snippet}

<Story name="Paper" asChild>{@render card("paper")}</Story>
<Story name="Stone" asChild>{@render card("stone")}</Story>
