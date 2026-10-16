<script lang="ts">
	import type { ReactionGroup } from "#lib/components/reaction/reactions.ts";
	import { formatCount } from "#lib/format.ts";
	import Separator from "#lib/components/ui/Separator.svelte";
	import User from "#lib/components/ui/User.svelte";

	interface Props {
		reactions: ReactionGroup[];
	}

	let { reactions }: Props = $props();
</script>

<div class="flex flex-col gap-xl">
	{#each reactions as reaction (reaction.kind)}
		<section class="flex flex-col">
			<p class="flex items-center gap-2xs typography-paragraph-small text-foreground-muted">
				<span class="typography-paragraph-large leading-none">{reaction.kind}</span>
				<Separator variant="dot" />
				<span>{formatCount(reaction.count)}</span>
			</p>
			<ul class="flex flex-col">
				{#each reaction.users as user, index (`${user.did}-${index}`)}
					<li><User did={user.did} handle={user.handle} link class="w-full py-xs" /></li>
				{/each}
			</ul>
		</section>
	{/each}
</div>
