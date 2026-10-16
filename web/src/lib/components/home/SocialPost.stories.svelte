<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import SocialPost from "#lib/components/home/SocialPost.svelte";
	import { socialPosts } from "#lib/components/home/content.ts";

	const { Story } = defineMeta({
		title: "Home/SocialPost",
		component: SocialPost,
		tags: ["autodocs"],
		args: { post: socialPosts[0]!, class: "max-w-compact" }
	});
</script>

<Story name="Default" />
<Story name="Short" args={{ post: socialPosts[3]! }} />
