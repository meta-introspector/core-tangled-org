<script lang="ts">
	import Bluesky from "#lib/components/icons/Bluesky.svelte";
	import SocialColumn from "#lib/components/home/SocialColumn.svelte";
	import type { SocialPostData } from "#lib/components/home/content.ts";

	interface Props {
		posts: SocialPostData[];
	}

	let { posts }: Props = $props();

	const left = $derived(posts.filter((_, i) => i % 2 === 0));
	const right = $derived(posts.filter((_, i) => i % 2 === 1));
</script>

<section class="px-md py-5xl md:px-xl md:py-28">
	<div
		class="mx-auto grid max-w-page grid-cols-1 items-center gap-3xl md:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]"
	>
		<div class="flex flex-col items-start gap-lg">
			<h2 class="text-4xl font-bold text-foreground-default md:text-5xl">Recent updates</h2>
			<p class="max-w-narrow typography-paragraph-large text-foreground-muted">
				The latest and greatest from the Tangled team.
			</p>
			<a
				href="https://bsky.app/profile/tangled.org"
				class="inline-flex items-center gap-xs font-medium text-foreground-default hover:underline"
			>
				<Bluesky class="size-4" />
				Follow @tangled.org
			</a>
		</div>

		<SocialColumn {posts} direction="left" duration={60} class="-mx-md py-xs sm:hidden" />
		<div
			class="-mx-xs hidden h-144 grid-cols-2 gap-md mask-y-from-80% mask-y-to-100% px-xs sm:grid"
		>
			<SocialColumn posts={left} direction="down" duration={50} />
			<SocialColumn posts={right} direction="up" duration={42} />
		</div>
	</div>
</section>
