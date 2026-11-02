import type { RepoDiff, RepoDiffFile } from "#lib/api/repoDiff.ts";

const zeroOid = "0".repeat(40);

const changed: RepoDiffFile = {
	key: "src/lib/components/repo/DiffView.svelte→src/lib/components/repo/DiffView.svelte",
	name: "src/lib/components/repo/DiffView.svelte",
	kind: "changed",
	stat: { insertions: 2, deletions: 1 },
	lines: 6,
	sides: {
		lhs: {
			path: "src/lib/components/repo/DiffView.svelte",
			oid: "1111111111111111111111111111111111111111",
			isBinary: false,
			isSubmodule: false,
			size: 60,
			content: "let treeOpen = true;\n"
		},
		rhs: {
			path: "src/lib/components/repo/DiffView.svelte",
			oid: "2222222222222222222222222222222222222222",
			isBinary: false,
			isSubmodule: false,
			size: 100,
			content: "let treeOpen = $state(true);\nlet allOpen = $state(true);\n"
		}
	}
};

const added: RepoDiffFile = {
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

const deleted: RepoDiffFile = {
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

const renamed: RepoDiffFile = {
	key: "src/lib/components/repo/PierreDiff.svelte→src/lib/components/repo/DiffFileCard.svelte",
	name: "src/lib/components/repo/DiffFileCard.svelte",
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
			path: "src/lib/components/repo/DiffFileCard.svelte",
			oid: "6666666666666666666666666666666666666666",
			isBinary: false,
			isSubmodule: false,
			size: 80,
			content: "let diffStyle: DiffStyle = 'unified';\n"
		}
	}
};

const binary: RepoDiffFile = {
	key: "assets/diff-icon.png→assets/diff-icon.png",
	name: "assets/diff-icon.png",
	kind: "changed",
	stat: { insertions: 0, deletions: 0 },
	lines: 0,
	note: "This is a binary file and will not be displayed."
};

const submodule: RepoDiffFile = {
	key: "vendor/pierre→vendor/pierre",
	name: "vendor/pierre",
	kind: "changed",
	stat: { insertions: 0, deletions: 0 },
	lines: 0,
	note: "Submodule pointer, not shown."
};

const stat = (files: RepoDiffFile[]) => ({
	insertions: files.reduce((n, f) => n + f.stat.insertions, 0),
	deletions: files.reduce((n, f) => n + f.stat.deletions, 0),
	files_changed: files.length
});

const mixedFiles = [changed, added, deleted, renamed, binary, submodule];

export const diff: RepoDiff = {
	files: mixedFiles,
	stat: stat(mixedFiles),
	contents: { inlineOld: false, oldRef: "old-ref", newRef: "new-ref" }
};

export const emptyDiff: RepoDiff = {
	files: [],
	stat: stat([]),
	contents: { inlineOld: false, oldRef: "old-ref", newRef: "new-ref" }
};
