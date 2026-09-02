<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import PullDiff from "$lib/components/repo/pulls/PullDiff.svelte";
	import type { PullDiff as PullDiffData, PullDiffDeps, PullDiffFile } from "$lib/api/pullDiff";

	// every file below inlines `content` on both sides, so `fetchSides` never
	// falls back to `deps.git`'s blob endpoint -- `deps` itself is never touched
	const deps = { ctx: {}, git: {} } as unknown as PullDiffDeps;

	const zeroOid = "0".repeat(40);

	const changed: PullDiffFile = {
		key: "src/lib/components/repo/pulls/PullDiff.svelte→src/lib/components/repo/pulls/PullDiff.svelte",
		name: "src/lib/components/repo/pulls/PullDiff.svelte",
		kind: "changed",
		stat: { insertions: 2, deletions: 1 },
		lines: 6,
		sides: {
			lhs: {
				path: "src/lib/components/repo/pulls/PullDiff.svelte",
				oid: "1111111111111111111111111111111111111111",
				isBinary: false,
				isSubmodule: false,
				size: 60,
				content: "let treeOpen = true;\n"
			},
			rhs: {
				path: "src/lib/components/repo/pulls/PullDiff.svelte",
				oid: "2222222222222222222222222222222222222222",
				isBinary: false,
				isSubmodule: false,
				size: 100,
				content: "let treeOpen = $state(true);\nlet allOpen = $state(true);\n"
			}
		}
	};

	const added: PullDiffFile = {
		key: "→src/lib/components/repo/pulls/PullFileTree.svelte",
		name: "src/lib/components/repo/pulls/PullFileTree.svelte",
		kind: "new",
		stat: { insertions: 3, deletions: 0 },
		lines: 4,
		sides: {
			lhs: { path: "", oid: zeroOid, isBinary: false, isSubmodule: false, size: 0 },
			rhs: {
				path: "src/lib/components/repo/pulls/PullFileTree.svelte",
				oid: "3333333333333333333333333333333333333333",
				isBinary: false,
				isSubmodule: false,
				size: 80,
				content: "interface Props {\n\tfiles: { name: string }[];\n}\n"
			}
		}
	};

	const deleted: PullDiffFile = {
		key: "src/lib/components/repo/pulls/PullOldPanel.svelte→",
		name: "src/lib/components/repo/pulls/PullOldPanel.svelte",
		kind: "deleted",
		stat: { insertions: 0, deletions: 4 },
		lines: 4,
		sides: {
			lhs: {
				path: "src/lib/components/repo/pulls/PullOldPanel.svelte",
				oid: "4444444444444444444444444444444444444444",
				isBinary: false,
				isSubmodule: false,
				size: 90,
				content: "<div>\n\told panel, replaced by PullFileTree\n</div>\n"
			},
			rhs: { path: "", oid: zeroOid, isBinary: false, isSubmodule: false, size: 0 }
		}
	};

	const renamed: PullDiffFile = {
		key: "src/lib/components/repo/PierreDiff.svelte→src/lib/components/repo/pulls/PullDiffFileCard.svelte",
		name: "src/lib/components/repo/pulls/PullDiffFileCard.svelte",
		oldName: "src/lib/components/repo/PierreDiff.svelte",
		kind: "renamed",
		stat: { insertions: 1, deletions: 1 },
		lines: 4,
		sides: {
			lhs: {
				path: "src/lib/components/repo/PierreDiff.svelte",
				oid: "5555555555555555555555555555555555555555",
				isBinary: false,
				isSubmodule: false,
				size: 70,
				content: "let diffStyle = 'unified';\n"
			},
			rhs: {
				path: "src/lib/components/repo/pulls/PullDiffFileCard.svelte",
				oid: "6666666666666666666666666666666666666666",
				isBinary: false,
				isSubmodule: false,
				size: 80,
				content: "let diffStyle: DiffStyle = 'unified';\n"
			}
		}
	};

	const binary: PullDiffFile = {
		key: "assets/diff-icon.png→assets/diff-icon.png",
		name: "assets/diff-icon.png",
		kind: "changed",
		stat: { insertions: 0, deletions: 0 },
		lines: 0,
		note: "This is a binary file and will not be displayed."
	};

	const submodule: PullDiffFile = {
		key: "vendor/pierre→vendor/pierre",
		name: "vendor/pierre",
		kind: "changed",
		stat: { insertions: 0, deletions: 0 },
		lines: 0,
		note: "Submodule pointer, not shown."
	};

	const mixedFiles = [changed, added, deleted, renamed, binary, submodule];

	const stat = (files: PullDiffFile[]) => ({
		insertions: files.reduce((n, f) => n + f.stat.insertions, 0),
		deletions: files.reduce((n, f) => n + f.stat.deletions, 0),
		files_changed: files.length
	});

	const diff: PullDiffData = {
		files: mixedFiles,
		stat: stat(mixedFiles),
		truncated: 0,
		contents: { inlineOld: false, oldRef: "old-ref", newRef: "new-ref" }
	};

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullDiff",
		component: PullDiff,
		tags: ["autodocs"],
		args: { deps, diff }
	});
</script>

<Story name="Mixed file kinds" />

<Story
	name="Truncated"
	args={{
		diff: {
			...diff,
			files: [
				...mixedFiles,
				{
					key: "generated/huge.lock→generated/huge.lock",
					name: "generated/huge.lock",
					kind: "changed",
					stat: { insertions: 0, deletions: 0 },
					lines: 0,
					note: "Not rendered: too many files in this diff."
				}
			],
			truncated: 1
		}
	}}
/>

<Story
	name="No change between two revisions"
	args={{ diff: { ...diff, files: [], stat: stat([]) } }}
/>

<Story name="Loading" args={{ diff: undefined, loading: true }} />

<Story
	name="Failed to load"
	args={{ diff: undefined, error: "Failed to load diff: gitmirror returned 500." }}
/>
