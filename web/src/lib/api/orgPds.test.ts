import { beforeEach, describe, expect, it, vi } from "vitest";
import { orgPdsSupportsDelegation, orgServiceDid } from "#lib/api/orgPds.ts";
import { didOf } from "#lib/api/syntax.ts";

const { resolve } = vi.hoisted(() => ({ resolve: vi.fn() }));

vi.mock("#lib/auth.svelte.ts", () => ({ identityResolver: { resolve } }));
describe("orgPdsSupportsDelegation", () => {
	const orgDid = didOf("did:plc:org");
	const fetchMock = vi.fn();

	beforeEach(() => {
		vi.resetAllMocks();
		vi.stubGlobal("fetch", fetchMock);
		resolve.mockResolvedValue({ did: orgDid, handle: "org.test", pds: "https://pds.example" });
	});

	it("probes the org's own pds: 200 is tranquil, 404 is not, errors reject", async () => {
		fetchMock.mockResolvedValueOnce(new Response(null, { status: 200 }));
		await expect(orgPdsSupportsDelegation(orgDid)).resolves.toBe(true);
		expect(fetchMock).toHaveBeenCalledWith(
			new URL("https://pds.example/xrpc/_delegation.getScopePresets")
		);

		fetchMock.mockResolvedValueOnce(new Response(null, { status: 404 }));
		await expect(orgPdsSupportsDelegation(orgDid)).resolves.toBe(false);

		fetchMock.mockResolvedValueOnce(new Response(null, { status: 503 }));
		await expect(orgPdsSupportsDelegation(orgDid)).rejects.toThrow(
			"The PDS at https://pds.example/ returned 503."
		);
	});

	it("derives the hosting tranquil did:web, or null when unsupported", async () => {
		fetchMock.mockResolvedValueOnce(new Response(null, { status: 200 }));
		await expect(orgServiceDid(orgDid)).resolves.toBe(didOf("did:web:pds.example"));
		fetchMock.mockResolvedValueOnce(new Response(null, { status: 404 }));
		await expect(orgServiceDid(orgDid)).resolves.toBeNull();
	});
});
