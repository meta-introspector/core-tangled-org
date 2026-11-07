<script lang="ts">
	import { resolve } from "$app/paths";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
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
					<li
						class={clickableRow({ class: "-mx-xs flex rounded-md px-xs py-xs" })}
						{@attach rowLink}
					>
						<RowLink
							href={resolve(`/${profileIdentifier(user.handle, user.did)}` as "/")}
							class="flex min-w-0"
						>
							<User did={user.did} handle={user.handle} />
						</RowLink>
					</li>
				{/each}
			</ul>
		</section>
	{/each}
</div>
