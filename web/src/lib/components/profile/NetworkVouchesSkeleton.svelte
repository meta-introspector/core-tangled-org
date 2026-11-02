<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import NetworkVouches from "#lib/components/profile/NetworkVouches.svelte";
	import { manyVouches } from "#lib/components/profile/NetworkVouches.samples.ts";
</script>

<Skeleton loading>
	<NetworkVouches subject="erin.tngl.sh" vouches={manyVouches} popover={false} />
</Skeleton>
