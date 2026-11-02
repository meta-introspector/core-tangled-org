import type { TagSummary } from "#lib/components/repo/types.ts";

export const skeletonTags: TagSummary[] = Array.from({ length: 30 }, (_, index) => {
	const hash = `${String(index).padStart(4, "0")}789abcdef0123456789abcdef0123456`.slice(0, 40);
	const annotated = index % 3 !== 2;
	return {
		name: `v1.${index}.0`,
		commitHash: hash,
		when: "2026-08-19T12:00:00Z",
		...(annotated
			? {
					taggerName: "alice",
					message:
						index % 2 === 0
							? `release v1.${index}.0\n\ngenerated loading geometry and panel edges`
							: `release v1.${index}.0`
				}
			: {})
	};
});
