import type { Did } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { getOrCreateDelegatedSession } from "$lib/api/actAs";
import { createOrg, createOrgAccount, ORG_HANDLE_SUFFIX, OrgSetupError } from "$lib/api/orgCreate";
import { provisionDelegate } from "$lib/api/delegation";

vi.mock("$lib/api/delegation", () => ({ provisionDelegate: vi.fn() }));
vi.mock("$lib/api/actAs", () => ({ getOrCreateDelegatedSession: vi.fn() }));

const service = { serviceUrl: "https://gate.example", serviceDid: "did:web:gate.example" };
const controllerDid = "did:plc:controller" as Did;
const controller = { sub: controllerDid } as OAuthUserAgent;
const orgAgent = {} as OAuthUserAgent;
const orgDid = "did:plc:org" as Did;
const fullHandle = `acme${ORG_HANDLE_SUFFIX}`;

beforeEach(() => {
	vi.resetAllMocks();
	vi.mocked(provisionDelegate).mockResolvedValue({
		did: orgDid,
		handle: fullHandle,
		controllerDid
	});
	vi.mocked(getOrCreateDelegatedSession).mockResolvedValue(orgAgent);
});

describe("createOrgAccount", () => {
	it("provisions through the gate with the normalized full handle", async () => {
		const org = await createOrgAccount(controller, " ACME ", service);

		expect(provisionDelegate).toHaveBeenCalledWith(controller, fullHandle, service);
		expect(org).toEqual({ did: orgDid, handle: fullHandle });
	});

	it("rejects an invalid handle before provisioning", async () => {
		await expect(createOrgAccount(controller, "bad.handle", service)).rejects.toThrow(/handle/);
		expect(provisionDelegate).not.toHaveBeenCalled();
	});
});

describe("createOrg", () => {
	it("provisions the account, then mints its first session", async () => {
		const events: string[] = [];
		vi.mocked(provisionDelegate).mockImplementation(async () => {
			events.push("account");
			return { did: orgDid, handle: fullHandle, controllerDid };
		});
		vi.mocked(getOrCreateDelegatedSession).mockImplementation(async () => {
			events.push("session");
			return orgAgent;
		});

		const org = await createOrg(controller, "acme", service);

		expect(events).toEqual(["account", "session"]);
		expect(getOrCreateDelegatedSession).toHaveBeenCalledWith(controller, orgDid);
		expect(org).toEqual({ did: orgDid, handle: fullHandle });
	});

	it("hands the created account back when the first sign-in fails", async () => {
		vi.mocked(getOrCreateDelegatedSession).mockRejectedValue(new Error("grant unavailable"));

		const failure = await createOrg(controller, "acme", service).catch((cause) => cause);

		expect(failure).toBeInstanceOf(OrgSetupError);
		expect((failure as OrgSetupError).org).toEqual({ did: orgDid, handle: fullHandle });
		expect((failure as OrgSetupError).message).toMatch(/grant unavailable/);
	});

	it("does not mint a session when provisioning fails", async () => {
		vi.mocked(provisionDelegate).mockRejectedValue(new Error("limit reached"));

		await expect(createOrg(controller, "acme", service)).rejects.toThrow(/limit reached/);
		expect(getOrCreateDelegatedSession).not.toHaveBeenCalled();
	});
});
