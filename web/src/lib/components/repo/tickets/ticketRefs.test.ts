import { afterEach, expect, it, vi } from "vitest";
import { clear } from "#lib/api/cache.ts";
import { loadTicketRefView } from "#lib/components/repo/tickets/ticketRefs.ts";

vi.mock("$app/env", () => ({ browser: true }));

afterEach(() => {
	clear();
	vi.unstubAllGlobals();
});

const target = { repoPath: "/alice.test/secret", rkey: "3kissue", label: "#3kissue" };

it("forgets a preview the previous account could see once the viewer changes", async () => {
	const fetch = vi.fn(async () => Response.json({ title: "private plans", state: "open" }));
	vi.stubGlobal("fetch", fetch);
	expect(await loadTicketRefView(target)).toMatchObject({ title: "private plans" });

	// what auth does when the account switches or signs out
	clear();
	fetch.mockImplementation(async () => new Response(null, { status: 404 }));
	expect(await loadTicketRefView(target)).toBeNull();
	expect(fetch).toHaveBeenCalledTimes(2);
});

it("asks again after a miss", async () => {
	const fetch = vi.fn(async () => new Response(null, { status: 404 }));
	vi.stubGlobal("fetch", fetch);
	expect(await loadTicketRefView(target)).toBeNull();
	fetch.mockImplementation(async () => Response.json({ title: "new", state: "open" }));
	expect(await loadTicketRefView(target)).toMatchObject({ title: "new" });
});
