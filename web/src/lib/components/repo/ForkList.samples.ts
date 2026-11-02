import type { RepoCardData } from "#lib/components/profile/types.ts";

const owners = [
	"erin.tngl.sh",
	"frank.tngl.sh",
	"grace.tngl.sh",
	"alice.tngl.sh",
	"heidi.invalid",
	"longer-handle-for-layout.test"
];

export const skeletonForks: RepoCardData[] = Array.from({ length: 50 }, (_, index) => ({
	name: "core",
	repoDid: `did:plc:${String(index).padStart(4, "0")}wgnygau7ed7b7wt5ux7y2`,
	ownerHandle: owners[index % owners.length],
	description: "Monorepo for Tangled",
	language: "Rust",
	createdAt: new Date(Date.UTC(2026, 7, 19 - index, 9, 0, 0)).toISOString()
}));
