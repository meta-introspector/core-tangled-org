<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import NetworkVouches from "#lib/components/profile/NetworkVouches.svelte";
	import { manyVouches } from "#lib/components/profile/NetworkVouches.samples.ts";
</script>

<Skeleton loading>
	<NetworkVouches vouches={manyVouches} popover={false} />
</Skeleton>
