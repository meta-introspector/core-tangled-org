import { expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createDeliberiClient, type DeliberiContext } from "#lib/api/deliberi.ts";
import {
	getUnreadCount,
	listNotifications,
	markAllNotificationsRead,
	markEntityNotificationsRead,
	updateNotificationSeen
} from "#lib/api/notifications.ts";
import type { Fetch } from "#lib/fetch.ts";

const audience = "did:web:deliberi.test#tangled_deliberi";
const entityAt = "at://did:plc:hiddenrepo/org.tangled.track.ticket/hidden-ticket";
const uri = `${entityAt}/notifications/1`;
const reply = { notifications: [{ uri, issueAt: entityAt }], count: 1 };

const methods: [string, (ctx: DeliberiContext) => Promise<unknown>, unknown?][] = [
	["listNotifications", listNotifications],
	["getUnreadCount", getUnreadCount],
	["markAllRead", markAllNotificationsRead, {}],
	["markEntityRead", (ctx) => markEntityNotificationsRead(ctx, entityAt), { entityAt }],
	["updateSeen", (ctx) => updateNotificationSeen(ctx, { uri, read: true }), { uri, read: true }]
];

it.each(methods)(
	"calls deliberi %s directly even with a pinned grant",
	async (name, call, body) => {
		const lxm = `org.tangled.temp.notification.${name}`;
		const pds = vi.fn<Fetch>(async (input) =>
			String(input).includes("getServiceAuth")
				? Response.json({ token: "jwt" })
				: Response.json(reply)
		);
		const fetch = vi.fn<Fetch>(async () => Response.json(reply));
		const agent = {
			handle: (path: string, init: RequestInit) =>
				pds(new URL(path, "https://pds.test"), init),
			session: { token: { scope: `rpc:${lxm}?aud=${encodeURIComponent(audience)}` } }
		} as unknown as OAuthUserAgent;
		const result = await call(
			createDeliberiClient({ deliberiUrl: "https://deliberi.test", agent, fetch })
		);
		const requests = pds.mock.calls.map(([input]) => new URL(String(input)));
		expect(requests.map((url) => url.pathname)).toEqual([
			"/xrpc/com.atproto.server.getServiceAuth"
		]);
		expect(Object.fromEntries(requests[0].searchParams)).toEqual({
			aud: audience,
			lxm,
			exp: expect.any(String)
		});
		expect(fetch).toHaveBeenCalledOnce();
		const [[input, init]] = fetch.mock.calls;
		expect(String(input)).toBe(`https://deliberi.test/xrpc/${lxm}`);
		expect(new Headers(init?.headers).get("authorization")).toBe("Bearer jwt");
		if (body) expect(JSON.parse(String(init?.body))).toEqual(body);
		else expect(result).toEqual(reply);
	}
);

it("does not fall back to wildcard audience grants for private notifications", async () => {
	const handle = vi.fn(async () => Response.json({ token: "jwt" }));
	const fetch = vi.fn<Fetch>(async () => Response.json(reply));
	const agent = {
		handle,
		session: { token: { scope: "rpc:org.tangled.temp.notification.listNotifications?aud=*" } }
	} as unknown as OAuthUserAgent;
	const ctx = createDeliberiClient({ deliberiUrl: "https://deliberi.test", agent, fetch });
	const result = await listNotifications(ctx).catch((cause: unknown) => cause);
	expect(handle).not.toHaveBeenCalled();
	expect(fetch).not.toHaveBeenCalled();
	expect(result).toMatchObject({ name: "MissingGrant" });
});
