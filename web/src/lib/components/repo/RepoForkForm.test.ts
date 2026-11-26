import { render } from "svelte/server";
import { expect, it, vi } from "vitest";
import { AUTH_KEY, type Auth } from "#lib/auth.svelte.ts";
import RepoForkForm from "#lib/components/repo/RepoForkForm.svelte";
import type { RepoInfo } from "#lib/components/repo/types.ts";

vi.mock("$app/state", () => ({ page: { data: {} } }));

const repo: RepoInfo = {
	uri: "at://did:plc:vault/org.tangled.repo.manifest/self",
	rkey: "vault",
	name: "vault",
	ownerDid: "did:plc:owner",
	ownerHandle: "owner.example",
	repoDid: "did:plc:vault",
	knot: "source.knot.example",
	private: true
};

it("keeps private forks private and on the source knot", () => {
	const { body } = render(RepoForkForm, {
		props: { repo, bobbinUrl: "https://bobbin.example" },
		context: new Map([[AUTH_KEY, { accounts: [] } as unknown as Auth]])
	});
	expect(body).toContain("Forks of private repositories are private.");
	expect(body).toContain("source.knot.example");
	expect(body).not.toContain("Select a knot");
});
