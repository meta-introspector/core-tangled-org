<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import RepoForkForm from "#lib/components/repo/RepoForkForm.svelte";
	import { repo } from "#lib/components/repo/RepoForkForm.samples.ts";

	const { Story } = defineMeta({
		title: "Repo/RepoForkForm",
		component: RepoForkForm,
		args: {
			repo,
			bobbinUrl: "https://bobbin.example.test"
		}
	});
</script>

<Story name="Skeleton fixture" parameters={{ auth: true }} />
