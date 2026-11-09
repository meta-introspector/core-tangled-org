import { describe, expect, it, vi } from "vitest";
import { load as loadIssue } from "#routes/[handle]/[repo]/issues/[rkey]/+page.server.ts";
import { load as loadPull } from "#routes/[handle]/[repo]/pulls/[rkey]/+layout.server.ts";
import { load as loadBarePull } from "#routes/[handle]/[repo]/pulls/[rkey]/+page.ts";

const REPO_DID = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";
const root = "/alice.test/core";
const ticket = (targetBranch?: string) => ({
	uri: `at://${REPO_DID}/org.tangled.track.ticket/4000`,
	author: { did: REPO_DID, handle: "alice.test" },
	title: { text: "A ticket" },
	state: "open",
	createdAt: "2026-10-01T00:00:00Z",
	targetBranch
});

const json = (body: unknown, status = 200) =>
	new Response(JSON.stringify(body), {
		status,
		headers: { "content-type": "application/json" }
	});

const makeEvent = (
	path: string,
	isDataRequest: boolean,
	respond: () => Response | Promise<Response>
) => {
	const url = new URL(`https://web.test${root}/${path}?test=value`);
	const fetchMock = vi.fn<(input: RequestInfo | URL, init?: RequestInit) => Promise<Response>>(
		async (input, init) => {
			if (String(input).includes("getTicketView")) return respond();
			if (String(init?.body).includes("getTicketView")) {
				const response = await respond();
				if (!response.ok) return response;
				return json({ output: await response.json(), data: {} });
			}
			return json({ items: [], output: { items: [] }, data: {} });
		}
	);
	return {
		fetchMock,
		event: {
			url,
			request: new Request(url),
			params: { handle: "alice.test", repo: "core", rkey: "4000" },
			isDataRequest,
			fetch: fetchMock,
			depends: vi.fn(),
			// the pull layout reads the discussion width cookie; issues don't
			cookies: { get: vi.fn(() => undefined) },
			parent: async () => ({
				publicConfig: { bobbinUrl: "https://bobbin.test" },
				repo: { repoDid: REPO_DID, ownerHandle: "alice.test", name: "core" }
			})
		}
	};
};

describe.each([
	{
		name: "issue",
		load: loadIssue,
		path: "issues/4000",
		wrongTicket: ticket("main"),
		rightTicket: ticket(),
		destination: `${root}/pulls/4000/latest?test=value`
	},
	{
		name: "pull",
		load: loadPull,
		path: "pulls/4000/latest",
		wrongTicket: ticket(),
		rightTicket: ticket("main"),
		destination: `${root}/issues/4000?test=value`
	}
])("$name ticket routing", ({ load, path, wrongTicket, rightTicket, destination }) => {
	describe.each([false, true])("isDataRequest=%s", (isDataRequest) => {
		it.each(["open", "closed", "completed"])(
			"redirects a %s ticket of the other type",
			async (state) => {
				const { event, fetchMock } = makeEvent(path, isDataRequest, () =>
					json({ ...wrongTicket, state })
				);
				await expect(load(event as never)).rejects.toMatchObject({
					status: 307,
					location: destination
				});
				expect(fetchMock).toHaveBeenCalledTimes(1);
			}
		);

		it("waits for the ticket type beyond the streaming window", async () => {
			vi.useFakeTimers();
			try {
				const { event } = makeEvent(
					path,
					isDataRequest,
					() =>
						new Promise((resolve) => setTimeout(() => resolve(json(wrongTicket)), 300))
				);
				const assertion = expect(load(event as never)).rejects.toMatchObject({
					status: 307,
					location: destination
				});
				await vi.advanceTimersByTimeAsync(300);
				await assertion;
			} finally {
				vi.useRealTimers();
			}
		});

		it("loads a ticket at the correct route without fetching it twice", async () => {
			const { event, fetchMock } = makeEvent(path, isDataRequest, () => json(rightTicket));
			const data = (await load(event as never))!;
			if ("page" in data) {
				expect(await data.page).toMatchObject({ kind: "ok" });
			} else {
				expect(await data.pullPage).toMatchObject({ pull: { rkey: "4000" } });
			}
			expect(
				fetchMock.mock.calls.filter(
					([input, init]) =>
						String(input).includes("getTicketView") ||
						String(init?.body).includes("getTicketView")
				)
			).toHaveLength(1);
		});

		it.each([404, 500])("keeps a ticket lookup failure as HTTP %s", async (status) => {
			const { event } = makeEvent(path, isDataRequest, () =>
				json(
					{
						error: status === 404 ? "RecordNotFound" : "InternalError",
						message: "failed"
					},
					status
				)
			);
			await expect(load(event as never)).rejects.toMatchObject({ status });
		});
	});
});

describe("bare pull URL", () => {
	it("waits for the parent type check before redirecting to latest", async () => {
		const { event } = makeEvent("pulls/4000", false, () => json(ticket()));
		await expect(
			loadBarePull({ ...event, parent: () => loadPull(event as never) } as never)
		).rejects.toMatchObject({ status: 307, location: `${root}/issues/4000?test=value` });
	});

	it("preserves the query string when selecting the latest PR version", async () => {
		const { event } = makeEvent("pulls/4000", false, () => json(ticket("main")));
		await expect(loadBarePull(event as never)).rejects.toMatchObject({
			status: 307,
			location: `${root}/pulls/4000/latest?test=value`
		});
	});
});
