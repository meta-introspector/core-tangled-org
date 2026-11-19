import type { RequestEvent } from "@sveltejs/kit";
import { busyHtml } from "#lib/server/busyPage.ts";
import { recordShed } from "#lib/server/metrics.ts";
import { stampPage, type PageHosts } from "#lib/server/page.ts";

type Release = () => void;

type GateLimits = { limit: number; queue: number; waitMs: number };

type Waiter = {
	admit: (release: Release | undefined) => void;
	timer: ReturnType<typeof setTimeout>;
};

// a permit outlives a body nobody reads for no longer than cloud run lets a request run
const MAX_HOLD_MS = 300_000;

export const createGate = ({ limit, queue, waitMs }: GateLimits) => {
	let active = 0;
	const waiting: Waiter[] = [];

	const permit = (): Release => {
		let held = true;
		const release = () => {
			if (!held) return;
			held = false;
			clearTimeout(expiry);
			const next = waiting.shift();
			if (next) {
				clearTimeout(next.timer);
				next.admit(permit());
			} else {
				active--;
			}
		};
		const expiry = setTimeout(release, MAX_HOLD_MS);
		expiry.unref?.();
		return release;
	};

	const enter = (): Promise<Release | undefined> => {
		if (active < limit) {
			active++;
			return Promise.resolve(permit());
		}
		if (waiting.length >= queue || waitMs <= 0) return Promise.resolve(undefined);
		return new Promise((admit) => {
			const waiter: Waiter = {
				admit,
				timer: setTimeout(() => {
					waiting.splice(waiting.indexOf(waiter), 1);
					admit(undefined);
				}, waitMs)
			};
			waiting.push(waiter);
		});
	};

	return { enter, active: () => active, queued: () => waiting.length };
};

type Gate = ReturnType<typeof createGate>;

export type AdmissionConfig = {
	ssrMaxInFlight?: number;
	ssrHeavyMaxInFlight?: number;
	ssrQueueMax?: number;
	ssrQueueWaitMs?: number;
};

type AdmissionEvent = Pick<RequestEvent, "request" | "route" | "url">;

type GateKind = "page" | "heavy";

// writes, probes, git and anything no route answers never wait
const UNGATED = new Set([
	"/oauth-client-metadata.json",
	"/oauth-cli-client-metadata.json",
	"/oauth-jwks.json",
	"/[handle]/info/refs",
	"/[handle]/[repo]/info/refs",
	"/[handle]/[repo]/git-upload-pack",
	"/[handle]/[repo]/git-receive-pack",
	"/[handle]/[repo]/git-upload-archive"
]);

// the expensive repo views, the ones crawlers walk file by file
const HEAVY = /^\/[^/]+\/[^/]+\/(?:tree|blob|raw|commit|history|compare)\//;

const gateKind = (event: AdmissionEvent): GateKind | undefined => {
	if (event.request.method !== "GET") return undefined;
	if (event.route.id === null || UNGATED.has(event.route.id)) return undefined;
	return HEAVY.test(event.url.pathname) ? "heavy" : "page";
};

const gates = new Map<string, Gate>();

const gateFor = (name: GateKind, limits: GateLimits) => {
	const key = `${name} ${limits.limit} ${limits.queue} ${limits.waitMs}`;
	let gate = gates.get(key);
	if (!gate) {
		gate = createGate(limits);
		gates.set(key, gate);
	}
	return gate;
};

// a heavy path takes the heavy budget when there is one, else the page budget. unset limits gate nothing
const pickGate = (kind: GateKind | undefined, config: AdmissionConfig) => {
	if (kind === undefined) return undefined;
	const queue = config.ssrQueueMax ?? 0;
	const waitMs = config.ssrQueueWaitMs ?? 0;
	const heavy = config.ssrHeavyMaxInFlight ?? 0;
	if (kind === "heavy" && heavy > 0)
		return { name: "heavy" as const, gate: gateFor("heavy", { limit: heavy, queue, waitMs }) };
	const page = config.ssrMaxInFlight ?? 0;
	if (page > 0)
		return { name: "page" as const, gate: gateFor("page", { limit: page, queue, waitMs }) };
	return undefined;
};

const NULL_BODY = new Set([101, 204, 205, 304]);

// the permit goes back once the body is done, streamed promises included
const releasingBody = (response: Response, release: Release): Response => {
	if (!response.body || NULL_BODY.has(response.status)) {
		release();
		return response;
	}
	const reader = response.body.getReader();
	const body = new ReadableStream<Uint8Array>({
		async pull(controller) {
			try {
				const { done, value } = await reader.read();
				if (done) {
					release();
					controller.close();
				} else {
					controller.enqueue(value);
				}
			} catch (cause) {
				release();
				controller.error(cause);
			}
		},
		cancel(reason) {
			release();
			return reader.cancel(reason);
		}
	});
	return new Response(body, response);
};

// 429 keeps intentional sheds out of 5xx error alerts. a browser gets the prerendered
// busy page, anything else (data requests, curl) the plain line
const shedResponse = (request: Request, hosts: PageHosts) => {
	const headers = { "retry-after": "2", "cache-control": "no-store" };
	if (busyHtml && request.headers.get("accept")?.includes("text/html"))
		return new Response(stampPage(busyHtml, request, hosts), {
			status: 429,
			headers: { ...headers, "content-type": "text/html; charset=utf-8" }
		});
	return new Response("Tangled is busy right now. Try again in a moment.", {
		status: 429,
		headers: { ...headers, "content-type": "text/plain" }
	});
};

// past its budget and a short wait, a request is turned away at once instead of holding a slot
export const admit = async (
	event: AdmissionEvent,
	config: AdmissionConfig & PageHosts,
	serve: () => Response | Promise<Response>
): Promise<Response> => {
	const picked = pickGate(gateKind(event), config);
	if (!picked) return serve();
	const release = await picked.gate.enter();
	if (!release) {
		recordShed(picked.name);
		return shedResponse(event.request, config);
	}
	try {
		return releasingBody(await serve(), release);
	} catch (error) {
		release();
		throw error;
	}
};
