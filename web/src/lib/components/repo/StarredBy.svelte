<script lang="ts">
	import type { ActorIdentifier, Did } from "@atcute/lexicons/syntax";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import StarredByContent from "#lib/components/repo/StarredByContent.svelte";

	interface Props {
		did: Did;
		handle: ActorIdentifier;
		createdAt: string;
	}

	let { did, handle, createdAt }: Props = $props();
</script>

<div class={clickableRow({ class: "px-md py-sm defer-render-20" })} {@attach rowLink}>
	<StarredByContent {did} {handle} {createdAt} />
</div>
