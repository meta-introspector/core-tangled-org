<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import IssueSearch from "./IssueSearch.svelte";

	const { Story } = defineMeta({
		title: "Repo/Issues/IssueSearch",
		component: IssueSearch,
		tags: ["autodocs"]
	});
</script>

<!-- seeds its value from the url's ?q= param, and the clear button appears
	after text enters the field -->
<Story name="Default">
	<div class="max-w-sm">
		<IssueSearch />
	</div>
</Story>
