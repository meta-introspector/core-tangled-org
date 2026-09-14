<script lang="ts">
	import CodeSearchView from "$lib/components/search/CodeSearchView.svelte";

	interface Props {
		query: string;
	}

	let { query }: Props = $props();
</script>

<CodeSearchView {query} />
