import { describe, expect, it, vi } from "vitest";
import { load } from "./+page.server";
import { TICKET_AUTHOR_DOCS } from "$lib/api/descriptors";
import { TYPE_MINIDOC } from "$lib/api/enrich";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";
const AUTHOR_DID = "did:plc:2zcfjzyocp6kapg6jc4eacok";

const jsonResponse = (body: unknown): Response =>
	new Response(JSON.stringify(body), {
		status: 200,
		headers: { "content-type": "application/json" }
	});

const pullsResponse = () =>
	jsonResponse({
		output: {
			items: [
				{
					uri: `at://${REPO_DID}/org.tangled.track.ticket/3mgftgdw6ad22`,
					cid: "bafyreidakrovoxr2yfueukylm44kthte5g3usyex27e5cqv3nkze7tfxb4",
					state: "completed",
					commentCount: 2,
					value: {
						title: { text: "fix: cli failures" },
						state: "completed",
						createdAt: "2026-08-04T09:00:00.000Z",
						targetBranch: "main",
						"x-tngl-editor": AUTHOR_DID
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

const makeEvent = () => {
	const fetchMock = vi
		.fn<typeof fetch>()
		.mockImplementation(async (input) =>
			String(input).includes("countPulls") ? jsonResponse({ count: 3 }) : pullsResponse()
		);
	return {
		fetchMock,
		event: {
			url: new URL("http://web.test/alice.test/core/pulls"),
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
	it("names the ticket's writer instead of the repo did", async () => {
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
				targets: ["items[].value.x-tngl-editor", "items[].uri"]
			}
		]);
	});
});
