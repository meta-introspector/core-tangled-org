import type { Did, Handle } from "@atcute/lexicons/syntax";

const handles = [
	"erin.tngl.sh",
	"frank.tngl.sh",
	"grace.tngl.sh",
	"alice.tngl.sh",
	"heidi.invalid",
	"longer-handle-for-layout.test"
] as const;

export const skeletonStarrers: { did: Did; handle: Handle; createdAt: string }[] = Array.from(
	{ length: 50 },
	(_, index) => ({
		did: `did:plc:${String(index).padStart(4, "0")}wgnygau7ed7b7wt5ux7y2`,
		handle: handles[index % handles.length],
		createdAt: new Date(Date.UTC(2026, 7, 19 - index, 9, 0, 0)).toISOString()
	})
);
