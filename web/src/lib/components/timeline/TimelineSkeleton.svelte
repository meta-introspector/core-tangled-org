<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import { feed } from "#lib/components/timeline/samples.ts";
	import Timeline from "#lib/components/timeline/Timeline.svelte";
</script>

<Skeleton loading>
	<Timeline {feed} />
</Skeleton>
