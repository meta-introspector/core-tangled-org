import { describe, expect, it, vi } from "vitest";
import { load } from "./+page.server";
import { TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { TYPE_MINIDOC } from "#lib/api/enrich.ts";
import type { Fetch } from "#lib/fetch.ts";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";
const AUTHOR_DID = "did:plc:2zcfjzyocp6kapg6jc4eacok";
const CLOSER_DID = "did:plc:closer5kapg6jc4eacokzzzz";

const json = (body: unknown, status = 200): Response =>
	new Response(JSON.stringify(body), {
		status,
		headers: { "content-type": "application/json" }
	});

const searchResponse = () =>
	json({
		output: {
			total: 31,
			stateCounts: { open: 21, closed: 10, completed: 3 },
			hits: [
				{
					uri: `at://${REPO_DID}/org.tangled.track.ticket/3mgftgdw6ad22`,
					cid: "bafyreidakrovoxr2yfueukylm44kthte5g3usyex27e5cqv3nkze7tfxb4",
					nsid: "org.tangled.track.ticket",
					score: 3.2,
					state: "open",
					commentCount: 4,
					author: AUTHOR_DID,
					value: {
						title: { text: "kelp crash on save" },
						state: "open",
						createdAt: "2026-08-04T09:00:00.000Z",
						"x-tngl-editor": CLOSER_DID
					}
				}
			]
		},
		data: {
			[AUTHOR_DID]: {
				[TICKET_AUTHOR_DOCS.source]: {
					[TYPE_MINIDOC]: { did: AUTHOR_DID, handle: "bob.tngl.sh" }
				}
			}
		}
	});

const invalidQuery = () =>
	json(
		{
			error: "InvalidQuery",
			message: "`is:nope` is not valid, expected open, closed or merged"
		},
		400
	);

const makeEvent = (search: string, respond: () => Response = searchResponse) => {
	const fetchMock = vi.fn<Fetch>().mockImplementation(async (input) => {
		if (String(input).includes("listDefinitions")) return json({ items: [] });
		if (String(input).includes("resolveMiniDoc")) {
			const identifier = new URL(String(input)).searchParams.get("identifier");
			if (identifier !== "bob.tngl.sh")
				return json({ error: "NotFound", message: "nope" }, 404);
			return json({
				did: AUTHOR_DID,
				handle: "bob.tngl.sh",
				pds: "https://pds.test",
				signing_key: "z"
			});
		}
		return respond();
	});
	return {
		fetchMock,
		event: {
			url: new URL(`http://web.test/alice.test/core/issues${search}`),
			fetch: fetchMock,
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				repo: { repoDid: REPO_DID, ownerHandle: "alice.test", name: "core" },
				counts: Promise.resolve({ stars: 0, issues: 21, pulls: 0, forks: 0 })
			})
		} as never
	};
};

const searchParams = (fetchMock: ReturnType<typeof makeEvent>["fetchMock"]) => {
	const [, request] = fetchMock.mock.calls.find(([url]) =>
		String(url).includes("enrichResponse")
	)!;
	const body = JSON.parse(String(request?.body));
	expect(body.xrpc).toBe("org.tangled.search.query");
	return body.params;
};

describe("issues load", () => {
	it("defaults to open issues and fills the list from search hits", async () => {
		const { event, fetchMock } = makeEvent("");
		const data = (await load(event))!;
		expect(data.query).toBe("is:open");
		const issues = await data.issues;
		expect(issues).toEqual([
			expect.objectContaining({
				rkey: "3mgftgdw6ad22",
				title: "kelp crash on save",
				state: "open",
				commentCount: 4,
				authorDid: AUTHOR_DID,
				authorHandle: "bob.tngl.sh"
			})
		]);
		await expect(data.openCount).resolves.toBe(21);
		await expect(data.closedCount).resolves.toBe(10);
		await expect(data.completedCount).resolves.toBe(3);
		await expect(data.pageCount).resolves.toBe(2);
		await expect(data.queryError).resolves.toBeNull();
		expect(searchParams(fetchMock)).toEqual({
			q: "is:open",
			repo: REPO_DID,
			nsid: "org.tangled.track.ticket",
			kind: "issue",
			limit: 30
		});
	});

	it("passes the search bar through and pages by offset", async () => {
		const { event, fetchMock } = makeEvent("?q=kelp%20label%3Abug&page=3");
		const data = (await load(event))!;
		expect(data.query).toBe("kelp label:bug");
		await data.issues;
		expect(searchParams(fetchMock)).toMatchObject({ q: "kelp label:bug", offset: 60 });
	});

	it("keeps old state and label links working", async () => {
		const { event, fetchMock } = makeEvent("?state=closed&label=good%20first%20issue");
		const data = (await load(event))!;
		expect(data.query).toBe(`is:closed label:"good first issue"`);
		await data.issues;
		expect(searchParams(fetchMock).q).toBe(`is:closed label:"good first issue"`);
	});

	it("lists everything when the bar is cleared", async () => {
		const { event, fetchMock } = makeEvent("?q=");
		const data = (await load(event))!;
		expect(data.query).toBe("");
		await data.issues;
		expect(searchParams(fetchMock)).not.toHaveProperty("q");
	});

	it("turns a rejected query into an inline message, not an error page", async () => {
		const { event } = makeEvent("?q=is%3Anope", invalidQuery);
		const data = (await load(event))!;
		await expect(data.issues).resolves.toEqual([]);
		await expect(data.queryError).resolves.toBe(
			"`is:nope` is not valid, expected open, closed or merged"
		);
		await expect(data.openCount).resolves.toBe(0);
		await expect(data.pageCount).resolves.toBe(1);
	});

	it("resolves author handles before searching", async () => {
		const { event, fetchMock } = makeEvent("?q=author%3Abob.tngl.sh");
		const data = (await load(event))!;
		expect(data.query).toBe("author:bob.tngl.sh");
		await data.issues;
		expect(searchParams(fetchMock).q).toBe(`author:${AUTHOR_DID}`);
	});

	it("resolves assignee handles before searching", async () => {
		const { event, fetchMock } = makeEvent("?q=assignee%3Abob.tngl.sh");
		const data = (await load(event))!;
		await data.issues;
		expect(searchParams(fetchMock).q).toBe(`assignee:${AUTHOR_DID}`);
	});

	it("reports an assignee handle that does not resolve", async () => {
		const { event } = makeEvent("?q=assignee%3Aghost.tngl.sh");
		const data = (await load(event))!;
		await expect(data.queryError).resolves.toBe("`assignee:ghost.tngl.sh` could not be found");
	});

	it("reports an author handle that does not resolve", async () => {
		const { event } = makeEvent("?q=author%3Aghost.tngl.sh");
		const data = (await load(event))!;
		await expect(data.issues).resolves.toEqual([]);
		await expect(data.queryError).resolves.toBe("`author:ghost.tngl.sh` could not be found");
	});

	it("still fails loudly when bobbin is down", async () => {
		const { event } = makeEvent("", () =>
			json({ error: "InternalError", message: "boom" }, 500)
		);
		const data = (await load(event))!;
		await expect(data.issues).rejects.toThrow();
	});
});
