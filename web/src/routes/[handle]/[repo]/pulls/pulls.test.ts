import { describe, expect, it, vi } from "vitest";
import { load } from "./+page.server";
import { TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { TYPE_MINIDOC } from "#lib/api/enrich.ts";
import type { Fetch } from "#lib/fetch.ts";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";
const AUTHOR_DID = "did:plc:2zcfjzyocp6kapg6jc4eacok";
const MERGER_DID = "did:plc:merger5kapg6jc4eacokzzzz";

const jsonResponse = (body: unknown): Response =>
	new Response(JSON.stringify(body), {
		status: 200,
		headers: { "content-type": "application/json" }
	});

const pullsResponse = () =>
	jsonResponse({
		output: {
			total: 1,
			stateCounts: { open: 4, closed: 2, completed: 1 },
			hits: [
				{
					uri: `at://${REPO_DID}/org.tangled.track.ticket/3mgftgdw6ad22`,
					nsid: "org.tangled.track.ticket",
					score: 0,
					cid: "bafyreidakrovoxr2yfueukylm44kthte5g3usyex27e5cqv3nkze7tfxb4",
					state: "completed",
					commentCount: 2,
					author: AUTHOR_DID,
					value: {
						title: { text: "fix: cli failures" },
						state: "completed",
						createdAt: "2026-08-04T09:00:00.000Z",
						targetBranch: "main",
						"x-tngl-editor": MERGER_DID
					}
				}
			]
		},
		// docs come back under the source that was asked for, reading another one
		// silently gives handle.invalid
		data: {
			[AUTHOR_DID]: {
				[TICKET_AUTHOR_DOCS.source]: {
					[TYPE_MINIDOC]: { did: AUTHOR_DID, handle: "bob.tngl.sh" }
				}
			}
		}
	});

const makeEvent = (search = "") => {
	const fetchMock = vi.fn<Fetch>().mockImplementation(async () => pullsResponse());
	return {
		fetchMock,
		event: {
			url: new URL(`http://web.test/alice.test/core/pulls${search}`),
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				repo: {
					repoDid: REPO_DID,
					ownerHandle: "alice.test",
					name: "core",
					git: { defaultBranch: "main", isEmpty: false }
				},
				counts: Promise.resolve({ stars: 0, issues: 0, pulls: 1, forks: 0 })
			})
		} as never
	};
};

describe("pulls load", () => {
	it("names whoever opened the pull, not whoever merged it", async () => {
		const { event, fetchMock } = makeEvent();
		const data = (await load(event))!;

		const pulls = await data.pulls;
		expect(pulls[0]).toMatchObject({
			authorDid: AUTHOR_DID,
			authorHandle: "bob.tngl.sh",
			title: "fix: cli failures",
			state: "completed"
		});

		const [, request] = fetchMock.mock.calls.find(([url]) =>
			String(url).includes("enrichResponse")
		)!;
		expect(JSON.parse(String(request?.body)).enrich).toEqual([
			{
				source: "org.tangled.track.ticket:.repo",
				type: TYPE_MINIDOC,
				targets: ["hits[].author", "hits[].uri"]
			}
		]);
	});

	it("searches pulls with the bar's query and reads tab counts from it", async () => {
		const { event, fetchMock } = makeEvent("?q=is%3Amerged%20kelp&page=2");
		const data = (await load(event))!;
		expect(data.query).toBe("is:merged kelp");
		await expect(data.completedCount).resolves.toBe(1);
		await expect(data.openCount).resolves.toBe(4);
		await expect(data.pageCount).resolves.toBe(1);

		const [, request] = fetchMock.mock.calls.find(([url]) =>
			String(url).includes("enrichResponse")
		)!;
		const body = JSON.parse(String(request?.body));
		expect(body.xrpc).toBe("org.tangled.search.query");
		expect(body.params).toEqual({
			q: "is:merged kelp",
			repo: REPO_DID,
			nsid: "org.tangled.track.ticket",
			kind: "pull",
			limit: 30,
			offset: 30
		});
	});
});
