<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SocialColumn from "#lib/components/home/SocialColumn.svelte";
	import { socialPosts } from "#lib/components/home/content.ts";

	const { Story } = defineMeta({
		title: "Home/SocialColumn",
		component: SocialColumn,
		tags: ["autodocs"],
		args: { posts: socialPosts, class: "h-[32rem] max-w-compact" }
	});
</script>

<Story name="Scrolling up" args={{ direction: "up" }} />
<Story name="Scrolling down" args={{ direction: "down" }} />
