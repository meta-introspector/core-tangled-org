<script lang="ts">
	import RepoForkForm from "#lib/components/repo/RepoForkForm.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";

	let { data } = $props();
</script>

<Pending>
	{@const repo = await data.repo}
	<RepoForkForm {repo} bobbinUrl={data.publicConfig.bobbinUrl} />
</Pending>
