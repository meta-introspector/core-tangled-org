<script lang="ts">
	import Heart from "$icon/heart";
	import MessageCircle from "$icon/message-circle";
	import Repeat2 from "$icon/repeat-2";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import type { SocialPostData } from "#lib/components/home/content.ts";
	import { plural } from "#lib/format.ts";

	interface Props {
		post: SocialPostData;
		class?: string;
	}

	let { post, class: className = "" }: Props = $props();

	const stats = $derived([
		{
			icon: MessageCircle,
			count: post.replies,
			label: plural(post.replies, "reply", "replies")
		},
		{ icon: Repeat2, count: post.reposts, label: plural(post.reposts, "repost", "reposts") },
		{ icon: Heart, count: post.likes, label: plural(post.likes, "like", "likes") }
	]);
</script>

<article
	class="flex flex-col gap-sm rounded-2xl border border-border-default bg-background-default p-lg shadow-small transition-[scale] duration-500 ease-spring hover:scale-[1.02] motion-reduce:transition-none {className}"
>
	<header class="flex items-center gap-xs">
		<Avatar handle={post.handle} size="large" />
		<div class="flex min-w-0 flex-col">
			<span class="truncate font-medium text-foreground-default">{post.name}</span>
			<span class="truncate typography-paragraph-small text-foreground-subtle"
				>@{post.handle} · {post.age}</span
			>
		</div>
	</header>
	<p class="typography-paragraph-large text-foreground-default">{post.text}</p>
	<footer class="flex items-center gap-lg typography-paragraph-small text-foreground-subtle">
		{#each stats as { icon: Icon, count, label } (label)}
			<span class="inline-flex items-center gap-2xs tabular-nums">
				<Icon class="size-3.5" aria-hidden="true" />
				{count}
				<span class="sr-only">{label}</span>
			</span>
		{/each}
	</footer>
</article>
