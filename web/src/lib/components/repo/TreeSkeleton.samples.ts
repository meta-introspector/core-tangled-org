export const skeletonTreeEntries = Array.from({ length: 24 }, (_, index) => ({
	name:
		index < 5
			? ["components", "routes", "tests", "README.md", "package.json"][index]!
			: `module-${index}.ts`,
	kind: index < 3 ? ("directory" as const) : ("file" as const),
	size: index < 3 ? 0 : 128 + index * 71,
	lastCommitHash: `${String(index).padStart(8, "0")}abcdef01234567`,
	lastCommitWhen: "2026-08-19T12:00:00Z",
	lastCommitMessage: [
		"align generated skeleton geometry",
		"preserve panel borders",
		"update repository components"
	][index % 3]
}));

export const skeletonTreeCommit = {
	hash: "0123456789abcdef0123456789abcdef01234567",
	shortHash: "01234567",
	subject: "align generated skeleton geometry",
	body: "",
	authorName: "alice",
	authorEmail: "alice@tangled.org",
	when: "2026-08-19T12:00:00Z"
};

export const skeletonTree: {
	files: typeof skeletonTreeEntries;
	readme: { filename: string; contents: string } | null;
	lastCommit: typeof skeletonTreeCommit | null;
} = { files: skeletonTreeEntries, readme: null, lastCommit: skeletonTreeCommit };
