<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullDiffPanel from "./PullDiffPanel.svelte";
	import type { ResolvedPathname } from "$app/types";

	const href = (path: string) => path as ResolvedPathname;

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullDiffPanel",
		component: PullDiffPanel,
		tags: ["autodocs"],
		args: {
			isInterdiff: false,
			version: 1,
			baseLabel: "base",
			headLabel: "head",
			diffHref: href("/tangled.org/core/pulls/at%3A%2F%2Fpull/1"),
			interdiffHref: href("/tangled.org/core/pulls/at%3A%2F%2Fpull/0..1"),
			canInterdiff: true,
			diff: {
				files: [
					{
						key: "src/main.rs→src/main.rs",
						name: "src/main.rs",
						kind: "changed" as const,
						stat: { insertions: 12, deletions: 3 },
						note: "Contents could not be loaded."
					}
				],
				stat: { insertions: 12, deletions: 3, files_changed: 1 },
				truncated: 0
			}
		}
	});
</script>

<Story name="Diff" />
<Story name="CommitRange" args={{ baseLabel: "01117fdd", headLabel: "9a925efe" }} />
<Story
	name="Interdiff"
	args={{
		isInterdiff: true,
		version1: 0,
		version2: 1,
		baseLabel: undefined,
		headLabel: undefined
	}}
/>
<Story name="FirstVersion" args={{ version: 0, canInterdiff: false }} />
<Story name="Loading" args={{ diff: undefined }} />
