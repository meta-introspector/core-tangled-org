import { expect } from "@playwright/test";
import { createHmac } from "node:crypto";
import { createServer, type IncomingHttpHeaders } from "node:http";
import type { AddressInfo } from "node:net";

import { spindleGet, spindlePost } from "./api";
import type { Account } from "./config";
import { sleep, stamp, until } from "./net";
import { resolve, type Ctx, type Lazy } from "./vocabulary";

export const WEBHOOKS = "org.tangled.temp.webhook";

export interface Delivery {
	method?: string;
	headers: IncomingHttpHeaders;
	raw: string;
	body: any;
}

// spindle and this process share the stack's network, and dev mode lets it dial loopback
const inboxes = new Map<string, Delivery[]>();
let serving: Promise<number> | undefined;

const serve = () =>
	(serving ??= new Promise<number>((ready) => {
		const server = createServer((req, res) => {
			const chunks: Buffer[] = [];
			req.on("data", (chunk) => chunks.push(chunk));
			req.on("end", () => {
				const raw = Buffer.concat(chunks).toString();
				const inbox = inboxes.get(req.url ?? "");
				if (!inbox) return void res.writeHead(404).end();
				let body: unknown;
				try {
					body = JSON.parse(raw);
				} catch {}
				inbox.push({ method: req.method, headers: req.headers, raw, body });
				res.end("ok");
			});
		});
		// the worker owns this server, a test run shouldn't wait on it
		server.unref();
		server.listen(0, "127.0.0.1", () => ready((server.address() as AddressInfo).port));
	}));

interface Hook {
	id: number;
	url: string;
	owner: Account;
	secret?: string;
	inbox: Delivery[];
	// how many deliveries the flow has accounted for so far
	taken: number;
}

const hooks = new WeakMap<Ctx, Hook>();
const hookOf = (ctx: Ctx) => {
	const hook = hooks.get(ctx);
	if (!hook) throw new Error("this step needs a webhook step before it");
	return hook;
};

export const hookOn =
	(events: string[], options: { secret?: string; active?: boolean } = {}) =>
	async (ctx: Ctx) => {
		const url = `http://127.0.0.1:${await serve()}/${stamp()}`;
		const inbox: Delivery[] = [];
		inboxes.set(new URL(url).pathname, inbox);
		// spindle takes a while to learn a new repo
		const id = await until<number>("spindle should take the webhook", 15_000, async () => {
			const made = await spindlePost(ctx.actor, `${WEBHOOKS}.createWebhook`, {
				repoDid: ctx.repo.did,
				url,
				events,
				...options
			});
			return [
				made.status === 200,
				`it answered ${made.status} ${JSON.stringify(made.body)}`,
				made.body?.id
			];
		});
		hooks.set(ctx, { id, url, owner: ctx.actor, secret: options.secret, inbox, taken: 0 });
	};

export const hookUrl = (ctx: Ctx) => hookOf(ctx).url;
export const hookId = (ctx: Ctx) => hookOf(ctx).id;

export const dropsHook = async (ctx: Ctx) => {
	const hook = hookOf(ctx);
	await spindlePost(hook.owner, `${WEBHOOKS}.deleteWebhook`, {
		repoDid: ctx.repo.did,
		id: hook.id
	});
};

interface Logged {
	deliveryId: string;
	webhookId: number;
	event: string;
	url: string;
	success: boolean;
	requestBody?: string;
	responseCode?: number;
}

const logOf = async (ctx: Ctx, hook: Hook) => {
	const reply = await spindleGet(hook.owner, `${WEBHOOKS}.getDeliveriesForWebhooks`, {
		repoDid: ctx.repo.did,
		ids: String(hook.id),
		limit: "100"
	});
	expect(reply.status, `spindle answered ${JSON.stringify(reply.body)}`).toBe(200);
	return reply.body.deliveries as Logged[];
};

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;

// the next delivery the flow hasn't accounted for has to be this event, so a repeat shows up as the wrong event
export const delivers =
	(event: string, userAgent: Lazy<string>, check: (body: any, ctx: Ctx) => void) =>
	async (ctx: Ctx) => {
		const hook = hookOf(ctx);
		await until(`the receiver should get ${event}`, 30_000, async () => [
			hook.inbox.length > hook.taken,
			`it has ${hook.inbox.length} deliveries, ${hook.taken} already checked`
		]);
		const got = hook.inbox[hook.taken++];
		const { headers, body } = got;

		expect(got.method).toBe("POST");
		expect(headers["x-tangled-event"]).toBe(event);
		expect(headers["content-type"]).toBe("application/json");
		expect(headers["user-agent"]).toBe(resolve(userAgent, ctx));
		expect(headers["x-tangled-hook-id"]).toBe(String(hook.id));
		expect(headers["x-tangled-delivery"]).toMatch(UUID);
		expect(headers["x-tangled-repo"]).toBe(body.repository.full_name);
		expect(headers["x-tangled-signature-256"]).toBe(
			hook.secret
				? `sha256=${createHmac("sha256", hook.secret).update(got.raw).digest("hex")}`
				: undefined
		);
		expect(body.repository.full_name).toMatch(new RegExp(`^${hook.owner.did}/.+`));
		expect(body.repository.owner).toEqual({ did: hook.owner.did });
		check(body, ctx);

		const deliveryId = headers["x-tangled-delivery"];
		const logged = await until<Logged>(
			`spindle's delivery log should list ${deliveryId}`,
			15_000,
			async () => {
				const entry = (await logOf(ctx, hook)).find((one) => one.deliveryId === deliveryId);
				return [Boolean(entry), `it has no such delivery`, entry];
			}
		);
		expect(logged).toMatchObject({
			webhookId: hook.id,
			event,
			url: hook.url,
			success: true,
			responseCode: 200,
			requestBody: got.raw
		});
	};

// a stray second delivery comes within a moment of the first, so give it that long
export const nothingMore = async (ctx: Ctx) => {
	const hook = hookOf(ctx);
	await sleep(3000);
	expect(
		hook.inbox.map((one) => one.headers["x-tangled-event"]),
		"the receiver got more than the flow expected"
	).toHaveLength(hook.taken);
	expect(await logOf(ctx, hook), "spindle logged more than the flow expected").toHaveLength(
		hook.taken
	);
};
