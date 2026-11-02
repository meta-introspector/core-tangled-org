import type { MirrorCommit } from "#lib/api/knotmirror.ts";
import type { RepoDiff } from "#lib/api/repoDiff.ts";
import { deps } from "#lib/components/repo/DiffView.samples.ts";

export const commit: MirrorCommit = {
	oid: "0123456789abcdef0123456789abcdef01234567",
	parents: ["abcdef0123456789abcdef0123456789abcdef01"],
	tree: "fedcba9876543210fedcba9876543210fedcba98",
	author: { name: "alice", email: "alice@tangled.org", when: "2026-07-28T09:00:00Z" },
	committer: { name: "cheri", email: "cheri@example.test", when: "2026-07-28T10:00:00Z" },
	message:
		"add a storybook fixture\n\nthis body is hidden until the disclosure button is pressed.\n\nCo-authored-by: riley <riley@example.test>",
	extraHeaders: [{ key: "change-id", value: "kqpuwoxzrnvs" }]
};

const before = `export interface Palette {
	background: string;
	foreground: string;
}

export const palette: Palette = {
	background: "white",
	foreground: "black"
};
`;

const after = `export interface Palette {
	background: string;
	foreground: string;
	accent: string;
}

export const palette: Palette = {
	background: "oklch(0.98 0 0)",
	foreground: "oklch(0.2 0 0)",
	accent: "oklch(0.62 0.18 250)"
};
`;

export const mirror = {
	deps,
	diff: {
		stat: { insertions: 6, deletions: 3, files_changed: 2 },
		contents: { oldRef: "abcdef01", newRef: "01234567" },
		files: [
			{
				key: "src/colors.ts→src/colors.ts",
				name: "src/colors.ts",
				kind: "changed",
				stat: { insertions: 6, deletions: 3 },
				lines: 12,
				sides: {
					lhs: {
						path: "src/colors.ts",
						oid: "1".repeat(40),
						isBinary: false,
						isSubmodule: false,
						size: before.length,
						content: before
					},
					rhs: {
						path: "src/colors.ts",
						oid: "2".repeat(40),
						isBinary: false,
						isSubmodule: false,
						size: after.length,
						content: after
					}
				}
			},
			{
				key: "assets/logo.png→assets/logo.png",
				name: "assets/logo.png",
				kind: "changed",
				stat: { insertions: 0, deletions: 0 },
				lines: 0,
				note: "This is a binary file and will not be displayed."
			}
		]
	} satisfies RepoDiff
};
