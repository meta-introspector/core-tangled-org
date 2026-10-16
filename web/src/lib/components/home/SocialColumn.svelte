<script lang="ts">
	import SocialPost from "#lib/components/home/SocialPost.svelte";
	import type { SocialPostData } from "#lib/components/home/content.ts";

	interface Props {
		posts: SocialPostData[];
		direction?: "up" | "down" | "left";
		duration?: number;
		class?: string;
	}

	let { posts, direction = "up", duration = 45, class: className = "" }: Props = $props();
</script>

{#if direction === "left"}
	<div class="group relative overflow-x-clip {className}">
		<div
			class="flex w-max animate-marquee-left group-hover:[animation-play-state:paused] motion-reduce:animate-none"
			style:animation-duration="{duration}s"
		>
			{#each [0, 1] as lap (lap)}
				<div
					class="flex w-max items-start gap-md pr-md"
					aria-hidden={lap === 1 ? "true" : undefined}
				>
					{#each posts as post, i (i)}
						<SocialPost {post} class="w-72 shrink-0" />
					{/each}
				</div>
			{/each}
		</div>
	</div>
{:else}
	<div class="group relative overflow-y-clip {className}">
		<div
			class="flex flex-col gap-md group-hover:[animation-play-state:paused] motion-reduce:animate-none {direction ===
			'up'
				? 'animate-marquee-up'
				: 'animate-marquee-down'}"
			style:animation-duration="{duration}s"
		>
			{#each [0, 1] as lap (lap)}
				{#each posts as post, i (`${lap}-${i}`)}
					<div aria-hidden={lap === 1 ? "true" : undefined} class="contents">
						<SocialPost {post} />
					</div>
				{/each}
			{/each}
		</div>
	</div>
{/if}
