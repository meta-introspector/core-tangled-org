<script lang="ts">
	import type { Snippet } from "svelte";
	import ProfilePopover from "#lib/components/profile/ProfilePopover.svelte";
	import User from "#lib/components/ui/User.svelte";
	import type * as OrgTangledActorDefs from "#lib/api/lexicons/types/org/tangled/actor/defs.ts";

	let {
		actor,
		verb,
		count,
		plural,
		children
	}: {
		actor: OrgTangledActorDefs.ProfileViewBasic;
		verb: string;
		count: number;
		plural: string;
		children: Snippet;
	} = $props();
</script>

<User
	profilePopover={ProfilePopover}
	handle={actor.handle}
	did={actor.did}
	avatarCid={actor.avatarCid ?? null}
	link
	class="gap-[calc(var(--spacing-word)+1px)]"
/>
<span>{verb}</span>
{#if count === 1}
	{@render children()}
{:else}
	<span>{count} {plural}</span>
{/if}
