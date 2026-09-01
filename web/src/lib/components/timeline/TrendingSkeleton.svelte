<script lang="ts">
	import TrendingUp from "$icon/trending-up";
	import timelineTrendingreposlistSkeletonFixture from "$lib/bones/timeline-trendingreposlist--skeleton-fixture.bones.json";
	import Bones from "$lib/components/ui/Bones.svelte";
	import PreviewCard from "./PreviewCard.svelte";
</script>

<PreviewCard title="Trending" icon={TrendingUp}>
	<div class="rounded-b bg-background-default py-1">
		<Bones capture={timelineTrendingreposlistSkeletonFixture} />
	</div>
</PreviewCard>
