// temporary: stands in for the knot's blame until the endpoint lands. the
// runs are seeded by path so a file keeps the same history between visits.

import type { Blame, BlameAuthor, BlameRun } from "./types";

const actor = (did: string, handle: string): BlameAuthor => ({ name: handle, did, handle });

const ACTORS: BlameAuthor[] = [
	actor("did:plc:wshs7t2adsemcrrd4snkeqli", "icyphox.sh"),
	actor("did:plc:hwevmowznbiukdf6uk5dwrrq", "oppi.li"),
	actor("did:plc:6nrhlvlsyjjqzrhmzqxdvsxv", "dawn.tangled.sh"),
	actor("did:plc:2ln4rjmxlhwmnqrjnkqf3vsm", "eti.tangled.sh"),
	{ name: "Ada Lovelace" }
];

const SUBJECTS = [
	"web: split the blob header out of the view",
	"web: stop the header from wrapping on narrow screens",
	"appview: return the last commit with the blob",
	"web: match the appview's long time format",
	"web: share one Intl formatter per format",
	"knot: cache tree entries per commit",
	"web: round relative times to the nearest unit",
	"web: drop the unused language override"
];

const hash = (seed: string): number => {
	let h = 2166136261;
	for (let i = 0; i < seed.length; i++) {
		h ^= seed.charCodeAt(i);
		h = Math.imul(h, 16777619);
	}
	return h >>> 0;
};

const rng = (state: number) => () => {
	state = (state + 0x6d2b79f5) | 0;
	let t = Math.imul(state ^ (state >>> 15), 1 | state);
	t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
	return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

const DAY = 86_400_000;

export const mockBlame = (seed: string, lines = 4000): Blame => {
	const next = rng(hash(seed));
	const runs: BlameRun[] = [];
	const now = Date.now();
	let start = 1;
	let age = 40 + next() * 600;

	while (start <= lines) {
		const count = 1 + Math.floor(next() * 14);
		const author = ACTORS[Math.floor(next() * ACTORS.length)];
		runs.push({
			start,
			count,
			commit: {
				sha: (hash(`${seed}:${start}`) * 2654435761)
					.toString(16)
					.padStart(12, "0")
					.slice(0, 12),
				subject: SUBJECTS[Math.floor(next() * SUBJECTS.length)],
				when: new Date(now - age * DAY).toISOString(),
				author
			}
		});
		start += count;
		// walk forward in time so the top of a file reads as its oldest part
		age = Math.max(0.1, age - next() * 40);
	}

	return runs;
};
