import { page } from "vitest/browser";
import { afterEach, expect, it, vi } from "vitest";
import { mount, unmount } from "svelte";
import { goto } from "$app/navigation";
import Welcome from "./+page.svelte";
import { load } from "./+page.ts";
import type { Fetch } from "#lib/fetch.ts";
import type { PageData, PageLoadEvent } from "./$types";

const { getAuth } = vi.hoisted(() => ({ getAuth: vi.fn() }));
vi.mock("#lib/auth.svelte.ts", () => ({ getAuth }));
vi.mock("$app/navigation", () => ({ goto: vi.fn() }));
vi.mock("$app/state", () => ({
	page: { url: new URL("https://tangled.test/welcome") },
	navigating: { current: null }
}));

const did = "did:plc:alice";
const bobbinUrl = "https://bobbin.test";
const collection = "org.tangled.actor.profile";
const uri = `at://${did}/${collection}/self`;
const cid = "bafyreidfayvfuwqa7qlnopdjiqrxzs6blmoeu4rujcjtnci5beludirz2a";
const existingProfile = {
	$type: collection,
	description: "my original bio",
	pronouns: "she/her",
	links: ["https://first.example", "https://second.example"],
	avatar: { $type: "blob", ref: { $link: cid }, mimeType: "image/png", size: 100 }
};

let component: ReturnType<typeof mount> | undefined;
afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
	vi.unstubAllGlobals();
	vi.resetAllMocks();
});

const openWelcome = async (profile: Record<string, unknown> | null = existingProfile) => {
	let record = profile;
	const handle = async (path: string, init: RequestInit) => {
		const url = new URL(path, "https://pds.test");
		switch (url.pathname) {
			case "/xrpc/com.atproto.repo.getRecord":
				return record
					? Response.json({ uri, cid, value: record })
					: Response.json({ error: "RecordNotFound" }, { status: 400 });
			case "/xrpc/com.atproto.repo.createRecord":
				if (record) {
					return Response.json(
						{ error: "InvalidRequest", message: "Record already exists" },
						{ status: 400 }
					);
				}
				record = JSON.parse(String(init.body)).record;
				return Response.json({ uri, cid });
			case "/xrpc/com.atproto.repo.putRecord": {
				const body = JSON.parse(String(init.body));
				if (body.swapRecord !== cid) {
					return Response.json({ error: "InvalidSwap" }, { status: 400 });
				}
				record = body.record;
				return Response.json({ uri, cid });
			}
			default:
				throw new Error(`Unexpected PDS request: ${path}`);
		}
	};
	const bobbinFetch: Fetch = async (input) => {
		switch (new URL(String(input)).pathname) {
			case "/xrpc/org.tangled.actor.getProfile":
				return Response.json({ error: "ProfileNotFound" }, { status: 404 });
			case "/xrpc/org.tangled.publicKey.listKeys":
				return Response.json({ items: [] });
			case "/xrpc/org.tangled.query.enrichResponse":
				return Response.json({ output: { people: [], repos: [] }, data: {} });
			case "/xrpc/org.tangled.bobbin.awaitRecord":
				return Response.json({ status: "indexed" });
			default:
				throw new Error(`Unexpected Bobbin request: ${input}`);
		}
	};
	vi.stubGlobal("fetch", bobbinFetch);
	vi.mocked(goto).mockResolvedValue();
	getAuth.mockReturnValue({ agent: { sub: did, handle }, bobbinUrl, currentDid: did });
	const parent = async () => ({ auth: { did }, publicConfig: { bobbinUrl } });
	const data = await load({ parent, fetch: bobbinFetch } as PageLoadEvent);
	component = mount(Welcome, {
		target: document.body,
		props: { data: { ...(await parent()), ...data } as PageData }
	});
	return () => record;
};

it("keeps an unindexed PDS profile when skipping onboarding", async () => {
	const saved = await openWelcome();
	await page.getByRole("button", { name: "Skip for now" }).click();
	await expect.poll(() => goto).toHaveBeenCalledWith("/");
	expect(saved()).toEqual(existingProfile);
});

it("keeps fields not edited in onboarding when saving an unindexed PDS profile", async () => {
	const saved = await openWelcome();
	await page.getByRole("textbox", { name: "Bio" }).fill("my updated bio");
	await page.getByRole("button", { name: "Skip for now" }).click();
	await expect.poll(() => goto).toHaveBeenCalledWith("/");
	expect(saved()).toEqual({ ...existingProfile, description: "my updated bio" });
});

it("keeps unseen links when adding a website to an unindexed PDS profile", async () => {
	const saved = await openWelcome();
	await page.getByRole("textbox", { name: "Website" }).fill("welcome.example");
	await page.getByRole("button", { name: "Skip for now" }).click();
	await expect.poll(() => goto).toHaveBeenCalledWith("/");
	expect(saved()).toEqual({
		...existingProfile,
		links: ["https://welcome.example/", ...existingProfile.links]
	});
});

it("creates a placeholder when skipping with no PDS profile", async () => {
	const saved = await openWelcome(null);
	await page.getByRole("button", { name: "Skip for now" }).click();
	await expect.poll(() => goto).toHaveBeenCalledWith("/");
	expect(saved()).toEqual({ $type: collection });
});
