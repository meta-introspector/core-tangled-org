<script lang="ts">
	import { Skeleton } from "skullet/svelte";
	import Readme from "#lib/components/repo/Readme.svelte";
	import { skeletonReadme } from "#lib/components/repo/RepoIndexPanel.samples.ts";
</script>

<Skeleton loading>
	<Readme
		filename="README.md"
		contents={skeletonReadme}
		markup={{ repo: "alice.test/tangled", ref: "main" }}
	/>
</Skeleton>
