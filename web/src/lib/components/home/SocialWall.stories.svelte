<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SocialWall from "#lib/components/home/SocialWall.svelte";
	import { socialPosts } from "#lib/components/home/content.ts";

	const { Story } = defineMeta({
		title: "Home/SocialWall",
		component: SocialWall,
		tags: ["autodocs"],
		parameters: { layout: "fullscreen" },
		args: { posts: socialPosts }
	});
</script>

<Story name="Default" />
