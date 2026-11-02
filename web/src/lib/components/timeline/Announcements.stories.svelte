<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Announcements from "#lib/components/timeline/Announcements.svelte";
	import type { BlogPost } from "#lib/components/timeline/types.ts";

	const posts: BlogPost[] = [
		{
			url: "https://tangled.org/blog/spindle-microvm",
			title: "Spindle learns to boot microVMs",
			subtitle: "Containers, Postgres, and non-NixOS images on CI.",
			date: "2025-05-28T00:00:00Z"
		},
		{
			url: "https://tangled.org/blog/vouching",
			title: "Building a web of trust",
			date: "2025-04-11T00:00:00Z"
		}
	];

	const { Story } = defineMeta({
		title: "Timeline/Announcements",
		component: Announcements,
		tags: ["autodocs"],
		args: { posts: [] }
	});
</script>

<Story name="Default" />

<Story name="With blog posts" args={{ posts }} />
