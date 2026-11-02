import type { BranchSummary } from "#lib/components/repo/types.ts";

const shapes: Omit<BranchSummary, "name" | "hash" | "isDefault">[] = [
	{ when: "2026-07-28T09:00:00Z", message: "merge pull request #42" },
	{ when: "2026-07-27T09:00:00Z", message: "add stories for everything" }
];

export const skeletonBranches: BranchSummary[] = Array.from({ length: 100 }, (_, index) => ({
	...shapes[index % shapes.length],
	name: index === 0 ? "main" : `feature/branch-${index}`,
	hash: `${String(index).padStart(8, "0")}abcdef0123456789abcdef0123456789`.slice(0, 40),
	isDefault: index === 0
}));
