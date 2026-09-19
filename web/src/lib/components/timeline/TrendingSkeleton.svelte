<script lang="ts">
	import TrendingUp from "$icon/trending-up";
	import timelineTrendingreposlistSkeletonFixture from "$lib/bones/timeline-trendingreposlist--skeleton-fixture.bones.json";
	import Bones from "$lib/components/ui/Bones.svelte";
	import PreviewCard from "$lib/components/timeline/PreviewCard.svelte";
</script>

<PreviewCard title="Trending" icon={TrendingUp}>
	<div class="rounded-b bg-background-default py-2xs">
		<Bones capture={timelineTrendingreposlistSkeletonFixture} />
	</div>
</PreviewCard>
