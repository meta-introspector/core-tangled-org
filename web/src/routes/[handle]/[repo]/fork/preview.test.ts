import { PRIVATE_REPOS } from "#lib/featurePreviews.ts";
import { expect, it, vi } from "vitest";
import { load } from "./+page.server";

vi.mock("#lib/server/account.ts", () => ({ requireAuth: () => ({ did: "did:plc:alice" }) }));

const open = (hidden: boolean, featurePreviews: string[]) =>
	load({
		parent: async () => ({ repo: { git: true, private: hidden }, featurePreviews })
	} as unknown as Parameters<typeof load>[0]);

it("hides the direct private fork page without the preview", async () => {
	await expect(open(true, [])).rejects.toMatchObject({ status: 404 });
});

it("keeps public forks and previewed private forks available", async () => {
	await expect(open(false, [])).resolves.toBeUndefined();
	await expect(open(true, [PRIVATE_REPOS])).resolves.toBeUndefined();
});
