<script lang="ts">
	import UserRoundCheck from "$icon/user-round-check";
	import type { SignOff } from "$lib/api/repo";
	import Avatar from "$lib/components/ui/Avatar.svelte";
	import Hovercard from "$lib/components/ui/Hovercard.svelte";

	interface Props {
		signOffs: SignOff[];
		class?: string;
	}

	let { signOffs, class: className }: Props = $props();
</script>

<Hovercard
	class={className}
	cardClass="px-2.5 py-2 select-text"
	side="right"
	openDelay={50}
	closeDelay={300}
>
	<UserRoundCheck
		class="size-4 shrink-0 cursor-pointer text-foreground-muted hover:text-foreground-default"
		role="img"
		aria-label={signOffs.length > 1 ? "Signed off by several people" : "Signed off"}
	/>
	{#snippet content()}
		<div class="flex flex-col gap-2">
			{#each signOffs as signOff (signOff.line)}
				<div class="flex items-center gap-2">
					<Avatar did={signOff.did} handle={signOff.name} />
					<span class="typography-monospace-regular whitespace-nowrap">
						{signOff.line}
					</span>
				</div>
			{/each}
		</div>
	{/snippet}
</Hovercard>
