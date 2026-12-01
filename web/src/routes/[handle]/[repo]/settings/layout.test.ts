import { afterEach, expect, it, vi } from "vitest";
import { getBrowserAuth } from "#lib/auth.svelte.ts";
import { accessFor } from "#lib/api/access.ts";
import { load } from "./+layout.ts";

vi.mock("$app/env", () => ({ browser: true }));
vi.mock("#lib/api/records.ts", () => ({ getRepo: vi.fn() }));
vi.mock("#lib/api/organizations.ts", () => ({ viewerOwnsOrganization: vi.fn(() => true) }));
vi.mock("@atcute/oauth-browser-client", async (original) => ({
	...(await original<Record<string, unknown>>()),
	configureOAuth: vi.fn(),
	getSession: vi.fn(async (sub: string) => ({ info: { sub } })),
	OAuthUserAgent: class {
		constructor(readonly session: { info: { sub: string } }) {}
		get sub() {
			return this.session.info.sub;
		}
	}
}));

afterEach(() => vi.unstubAllGlobals());

it("uses the configured Pocket audience when repository settings load before the root layout", async () => {
	vi.stubGlobal("window", new EventTarget());
	const ownerDid = "did:plc:org";
	const pocketServiceDid = "did:web:pocket.test";
	const event = {
		parent: async () => ({
			auth: { did: "did:plc:controller", handle: "controller.test" },
			viewer: null,
			publicConfig: {
				bobbinUrl: "https://bobbin.test",
				delegationDid: "did:web:tranquil.test",
				pocketServiceDid,
				deliberiUrl: "",
				migratorUrl: "",
				sitesUrl: "",
				moderationServiceDid: "",
				oauthClientAssertion: false
			},
			viewerAccess: accessFor("collaborator"),
			repo: { ownerDid }
		})
	} as unknown as Parameters<typeof load>[0];

	expect(getBrowserAuth()).toBeNull();
	await expect(load(event)).resolves.toMatchObject({ actAs: ownerDid });
	expect(getBrowserAuth()?.pocketServiceDid).toBe(pocketServiceDid);
});
