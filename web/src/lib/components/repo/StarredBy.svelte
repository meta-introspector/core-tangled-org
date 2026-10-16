<script lang="ts">
	import Card from "#lib/components/ui/Card.svelte";
	import StarredByContent from "#lib/components/repo/StarredByContent.svelte";

	interface Props {
		did: string;
		handle: string;
		createdAt: string;
	}

	let { did, handle, createdAt }: Props = $props();
</script>

<Card border padding="small" class="defer-render-20">
	<StarredByContent {did} {handle} {createdAt} />
</Card>
