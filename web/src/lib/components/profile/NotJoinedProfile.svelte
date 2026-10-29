<script lang="ts">
	import FollowButton from "#lib/components/profile/FollowButton.svelte";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import LayerCard from "#lib/components/ui/LayerCard.svelte";
	import LayerCardPrimary from "#lib/components/ui/LayerCardPrimary.svelte";

	interface Props {
		identity: { did: string; handle: string };
		viewerFollowRkey?: string | null;
	}

	let { identity, viewerFollowRkey }: Props = $props();
</script>

<LayerCard as="section" data-testid="profileNotJoined" class="relative text-foreground-default">
	<div class="h-[calc(5.5625rem-var(--layer-gap)-1px)]"></div>
	<LayerCardPrimary padding="none" class="static overflow-visible">
		<div
			class="absolute top-5.25 left-1/2 size-32 -translate-x-1/2 rounded-full bg-background-default sm:left-6 sm:translate-x-0"
		>
			<Avatar
				did={identity.did}
				handle={identity.handle}
				size="full"
				pixels={128}
				loading="eager"
			/>
		</div>
		<div
			class="sm:absolute sm:top-11.5 sm:right-4 sm:left-43 sm:flex sm:items-center sm:gap-md"
		>
			<h1
				title={identity.handle}
				class="max-w-full truncate px-xl pt-30.75 typography-heading-4 sm:min-w-0 sm:flex-1 sm:px-none sm:pt-none"
			>
				{identity.handle}
			</h1>
			<div
				class="absolute inset-x-4 top-39.25 flex items-center justify-center gap-2xs sm:static sm:shrink-0 sm:justify-end"
			>
				<div class="min-w-23 shrink-0">
					<FollowButton profileDid={identity.did} initialRkey={viewerFollowRkey} />
				</div>
			</div>
		</div>
		<p
			class="flex min-h-16 items-center px-xl pt-sm pb-xl typography-paragraph-regular text-pretty text-foreground-muted sm:ml-39 sm:px-md sm:py-sm"
		>
			This user hasn't joined Tangled yet. Let them know we're waiting for them!
		</p>
	</LayerCardPrimary>
</LayerCard>
