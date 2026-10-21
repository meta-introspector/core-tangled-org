<script lang="ts">
	import LanguageStats from "#lib/components/repo/LanguageStats.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	<LanguageStats languages={await data.languages} />
</Pending>
