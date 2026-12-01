import { afterEach, describe, expect, it, vi } from "vitest";
import type { Fetch } from "#lib/fetch.ts";
import { GET } from "./+server";

const resolveRepoFromParams = vi.hoisted(() => vi.fn());
vi.mock("#lib/server/repo.ts", () => ({ resolveRepoFromParams }));

const repoDid = "did:plc:repoproof";
const sha = "a".repeat(40);
afterEach(() => vi.unstubAllGlobals());

const getStatuses = (visibility: "public" | "private") => {
	resolveRepoFromParams.mockResolvedValue({
		view: {
			uri: `at://${repoDid}/org.tangled.repo.manifest/self`,
			value: { visibility, spindle: "spindle.example.com" }
		}
	});
	const fetch = vi.fn<Fetch>(async () => Response.json({ pipelines: [] }));
	vi.stubGlobal("fetch", fetch);
	const url = new URL(`https://tangled.org/alice/owned/commit-statuses?sha=${sha}`);
	const response = GET({ url, fetch } as unknown as Parameters<typeof GET>[0]);
	return { response, fetch };
};

describe("GET /[handle]/[repo]/commit-statuses", () => {
	it("does not ask spindle anonymously even when the viewer can read the private repo", async () => {
		const { response, fetch } = getStatuses("private");
		const result = await Promise.resolve(response).then(
			(response) => response.status,
			(error: { status: number }) => error.status
		);
		expect(
			fetch,
			"private commit statuses belong to the authorized browser path"
		).not.toHaveBeenCalled();
		expect(result).toBe(404);
	});

	it("still reads a public repo's statuses without a viewer token", async () => {
		const { response, fetch } = getStatuses("public");
		expect((await response).status).toBe(200);
		expect(fetch).toHaveBeenCalledTimes(1);
		const [input, init] = fetch.mock.calls[0];
		const sent = new URL(input instanceof Request ? input.url : String(input));
		expect(sent.origin).toBe("https://spindle.example.com");
		expect(sent.pathname).toBe("/xrpc/org.tangled.ci.queryPipelines");
		expect(sent.searchParams.get("repo")).toBe(repoDid);
		expect(
			new Headers(input instanceof Request ? input.headers : init?.headers).get(
				"authorization"
			)
		).toBeNull();
	});
});
