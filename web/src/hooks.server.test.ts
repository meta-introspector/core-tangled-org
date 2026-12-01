import { isRedirect } from "@sveltejs/kit";
import type { ResolveOptions } from "@sveltejs/kit/hooks";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createSecureServer, type Http2Session } from "node:http2";
import type { AddressInfo } from "node:net";
import { Agent, fetch as undiciFetch } from "undici";
import { ClientResponseError } from "#lib/api/client.ts";
import { handle, handleFetch, upstreamPool } from "./hooks.server";
import { points, total } from "#lib/server/metrics.testing.ts";
import { fetchPublic, publicOnly } from "#lib/publicFetch.ts";
import type { Fetch } from "#lib/fetch.ts";

const config = vi.hoisted(() => ({
	sitemapUrl: "",
	bobbinUrl: "https://bobbin.test",
	avatarUrl: "https://avatar.test",
	camoUrl: "https://camo.test",
	upstreamTimeoutMs: 15_000,
	ssrMaxInFlight: 0,
	ssrHeavyMaxInFlight: 0,
	ssrQueueMax: 0,
	ssrQueueWaitMs: 0
}));
vi.mock("#lib/server/config.ts", () => ({ getConfig: () => config }));
// tests have no build; a shed stays plain text unless a test sets a page
const busy = vi.hoisted(() => ({ html: undefined as string | undefined }));
vi.mock("#lib/server/busyPage.ts", () => ({
	get busyHtml() {
		return busy.html;
	}
}));
const env = vi.hoisted(() => ({ building: false }));
vi.mock("$app/env", async (original) => ({
	...(await original<typeof import("$app/env")>()),
	get building() {
		return env.building;
	}
}));
const repos = vi.hoisted(() => ({ resolveActor: vi.fn() }));
vi.mock("#lib/api/actorIdentity.ts", () => repos);

const run = (
	path: string,
	binding?: (request: Request) => Promise<Response>,
	routeId: string | null = null,
	headers?: HeadersInit,
	extra: {
		cookies?: ReturnType<typeof jar>;
		isDataRequest?: boolean;
		params?: Record<string, string>;
	} = {}
) => {
	const resolve = vi.fn(async () => new Response("page"));
	const url = new URL(`https://next.tangled.org${path}`);
	const event = {
		url,
		route: { id: routeId },
		params: extra.params ?? {},
		fetch: vi.fn(),
		request: new Request(url, { headers }),
		platform: binding ? { env: { SITEMAP: { fetch: binding } } } : undefined,
		locals: {},
		cookies: extra.cookies ?? jar({}),
		isDataRequest: extra.isDataRequest ?? false
	};
	return { res: handle({ event, resolve } as unknown as Parameters<typeof handle>[0]), resolve };
};

const jar = (values: Record<string, string>) => ({ get: (name: string) => values[name] });

const alice = "did:plc:alice";
const bob = "did:plc:bob";
const viewerJwt = (sub: string) =>
	[{ alg: "ES256K" }, { sub, iat: 1_700_000_000, exp: 1_700_604_800 }]
		.map((part) => Buffer.from(JSON.stringify(part)).toString("base64url"))
		.concat("sig")
		.join(".");

beforeEach(() => {
	config.sitemapUrl = "";
	repos.resolveActor.mockReset().mockResolvedValue(null);
	vi.spyOn(console, "warn").mockImplementation(() => {});
});
afterEach(() => {
	vi.unstubAllGlobals();
	env.building = false;
});

describe("handle: legacy redirects", () => {
	it.each([
		["/@alice.test", 302, "/alice.test"],
		["/@alice.test/core/tree/main?x=1", 302, "/alice.test/core/tree/main?x=1"],
		["/%40alice.test/core", 302, "/alice.test/core"],
		[
			"/@tangled.org/core/info/refs?service=git-upload-pack",
			302,
			"/tangled.org/core/info/refs?service=git-upload-pack"
		],
		["/tangled.sh", 301, "/tangled.org"],
		["/@tangled.sh", 301, "/tangled.org"],
		["/tangled.sh/core/issues?state=open", 301, "/tangled.org/core/issues?state=open"],
		["/@tangled.sh/core", 301, "/tangled.org/core"]
	])("sends %s to %s %s", async (path, status, location) => {
		const { res, resolve } = run(path);
		const out = await res;
		expect([out.status, out.headers.get("location")]).toEqual([status, location]);
		expect(resolve).not.toHaveBeenCalled();
	});

	it.each([
		"/tangled.shop/core",
		"/tangled.org/core",
		"/did:plc:j5hmlfdrwkvtxm7cjmu7j2is/info/refs",
		"/@did:plc:j5hmlfdrwkvtxm7cjmu7j2is",
		"/@",
		"/@not a handle",
		"/settings",
		"/login",
		"/alice.test/@core",
		"/%E0%A4%A/core",
		"/%zz"
	])("leaves %s to the routes", async (path) => {
		const { res, resolve } = run(path);
		await res;
		expect(resolve).toHaveBeenCalled();
	});
});

describe("handle: repo did permalinks", () => {
	const repoDid = "did:plc:j5hmlfdrwkvtxm7cjmu7j2is";
	const redirected = async (res: ReturnType<typeof handle>) => {
		try {
			const out = await res;
			if (out.headers.has("location")) return [out.status, out.headers.get("location")];
		} catch (thrown) {
			if (isRedirect(thrown)) return [thrown.status, thrown.location];
			throw thrown;
		}
		return null;
	};

	beforeEach(() => {
		repos.resolveActor.mockImplementation(async (_, did: string) =>
			did === repoDid
				? {
						actor: { did: alice, handle: "tangled.org" },
						repo: { value: { declaration: { name: "core" } } }
					}
				: null
		);
	});

	it.each([
		["", "/tangled.org/core"],
		["/issues", "/tangled.org/core/issues"],
		["/issues/12", "/tangled.org/core/issues/12"],
		["/tree/main/web/src?x=1", "/tangled.org/core/tree/main/web/src?x=1"]
	])("sends the repo did%s to the repo", async (rest, location) => {
		const { res, resolve } = run(`/${repoDid}${rest}`);
		expect(await redirected(res)).toEqual([307, location]);
		expect(resolve).not.toHaveBeenCalled();
	});

	it.each(["/did:plc:aaaaaaaaaaaaaaaaaaaaaaaa", "/did:plc:aaaaaaaaaaaaaaaaaaaaaaaa/core"])(
		"leaves %s, a did that isn't a repo, to the routes",
		async (path) => {
			const { res, resolve } = run(path);
			expect(await redirected(res)).toBeNull();
			expect(resolve).toHaveBeenCalled();
		}
	);

	it("leaves git's info/refs at the permalink to its route without a lookup", async () => {
		const { res, resolve } = run(`/${repoDid}/info/refs`, undefined, "/[handle]/info/refs");
		expect(await redirected(res)).toBeNull();
		expect(resolve).toHaveBeenCalled();
		expect(repos.resolveActor).not.toHaveBeenCalled();
	});

	it("keeps a signed-in permalink out of caches, since a private repo's url is in it", async () => {
		const { res } = run(`/${repoDid}`, undefined, null, undefined, {
			cookies: signedIn(alice)
		});
		const out = await res;
		expect([out.status, out.headers.get("location"), out.headers.get("cache-control")]).toEqual(
			[307, "/tangled.org/core", "private, no-store"]
		);
	});

	it("leaves a data request's redirect to kit, which keeps it out of caches itself", async () => {
		const { res } = run(`/${repoDid}/issues`, undefined, null, undefined, {
			cookies: signedIn(alice),
			isDataRequest: true
		});
		await expect(res).rejects.toMatchObject({
			status: 307,
			location: "/tangled.org/core/issues"
		});
	});

	it("doesn't look up a handle", async () => {
		const { res } = run("/tangled.org/core");
		await res;
		expect(repos.resolveActor).not.toHaveBeenCalled();
	});
});

describe("handle: repository settings", () => {
	const request = (suffix = "", isDataRequest = false, accept?: string) =>
		run(
			`/alice.test/secret/settings${suffix}`,
			undefined,
			`/[handle]/[repo]/settings${suffix}`,
			accept ? { accept } : undefined,
			{
				cookies: signedIn(alice),
				params: { handle: "alice.test", repo: "secret" },
				isDataRequest
			}
		);

	it.each([
		["", "text/html,application/xhtml+xml,*/*;q=0.8", "text/html"],
		["/access/new", "*/*", "text/html"],
		["/access", "text/html;q=0.8, application/json;q=0.3", "text/html"],
		["/access", "application/json", "application/json"]
	])("wraps the settings%s refusal for %s", async (suffix, accept, type) => {
		repos.resolveActor.mockRejectedValue(
			new ClientResponseError({
				status: 404,
				headers: new Headers(),
				data: { error: "RecordNotFound", message: "record not found <&>" }
			})
		);
		const { res, resolve } = request(suffix, false, accept);
		const response = await res;
		expect(response.status).toBe(404);
		expect(response.headers.get("content-type")).toContain(type);
		expect(response.headers.get("vary")).toBe("accept");
		if (type === "text/html") {
			expect(await response.text()).toMatch(
				/<!doctype html>.*record not found &lt;&amp;&gt;/s
			);
		} else {
			expect(await response.json()).toMatchObject({ message: "record not found <&>" });
		}
		expect(response.headers.get("content-security-policy")).toBe("frame-ancestors 'none'");
		expect(response.headers.get("x-frame-options")).toBe("DENY");
		expect(response.headers.get("cache-control")).toBe("private, no-store");
		expect(resolve).not.toHaveBeenCalled();
	});

	it("leaves data requests to the repo layout", async () => {
		const { res, resolve } = request("/access/new", true);
		expect((await res).status).toBe(200);
		expect(resolve).toHaveBeenCalledOnce();
		expect(repos.resolveActor).not.toHaveBeenCalled();
	});
});

describe("handle: sitemaps", () => {
	it("prefers the worker binding", async () => {
		config.sitemapUrl = "https://sitemap.test";
		const binding = vi.fn(async () => new Response("bound"));
		const network = vi.fn();
		vi.stubGlobal("fetch", network);
		const { res } = run("/sitemap.xml", binding);
		await expect((await res).text()).resolves.toBe("bound");
		expect(network).not.toHaveBeenCalled();
	});

	it.each(["/sitemap.xml", "/sitemaps/repos-3.xml?v=2"])(
		"fetches %s from SITEMAP_URL without a binding, dropping the decoded encoding",
		async (path) => {
			config.sitemapUrl = "https://sitemap.test";
			const network = vi.fn(
				async (_: string) =>
					new Response("<urlset/>", {
						headers: {
							"content-type": "application/xml",
							"content-encoding": "gzip",
							"content-length": "9"
						}
					})
			);
			vi.stubGlobal("fetch", network);
			const { res, resolve } = run(path);
			const out = await res;
			expect(network).toHaveBeenCalledWith(`https://sitemap.test${path}`);
			expect(resolve).not.toHaveBeenCalled();
			await expect(out.text()).resolves.toBe("<urlset/>");
			expect(out.headers.get("content-type")).toBe("application/xml");
			expect(out.headers.get("content-encoding")).toBeNull();
			expect(out.headers.get("content-length")).toBeNull();
		}
	);

	it("falls through to the app with neither", async () => {
		const network = vi.fn();
		vi.stubGlobal("fetch", network);
		const { res, resolve } = run("/sitemap.xml");
		await expect((await res).text()).resolves.toBe("page");
		expect(resolve).toHaveBeenCalledOnce();
		expect(network).not.toHaveBeenCalled();
	});
});

describe("handle: security headers", () => {
	const page = async (response: Response) => {
		const url = new URL("https://next.tangled.org/someone/repo");
		const event = {
			url,
			route: { id: null },
			request: new Request(url),
			platform: undefined,
			locals: {},
			cookies: jar({})
		};
		const resolve = vi.fn(async () => response);
		return handle({ event, resolve } as unknown as Parameters<typeof handle>[0]);
	};

	it("adds them to a rendered response", async () => {
		const res = await page(new Response("page"));
		expect(Object.fromEntries(res.headers)).toMatchObject({
			"x-content-type-options": "nosniff",
			"referrer-policy": "strict-origin-when-cross-origin",
			"x-frame-options": "DENY",
			"content-security-policy": "frame-ancestors 'none'"
		});
		await expect(res.text()).resolves.toBe("page");
	});

	it("keeps a header the route set itself", async () => {
		const own = "sandbox; default-src 'none'";
		const res = await page(
			new Response("raw", { headers: { "content-security-policy": own } })
		);
		expect(res.headers.get("content-security-policy")).toBe(own);
		expect(res.headers.get("x-frame-options")).toBe("DENY");
	});

	it("copies a response whose headers can't be changed", async () => {
		const res = await page(Response.redirect("https://cdn.example.com/a", 302));
		expect(res.status).toBe(302);
		expect(res.headers.get("location")).toBe("https://cdn.example.com/a");
		expect(res.headers.get("x-content-type-options")).toBe("nosniff");
	});
});

describe("handle: page head", () => {
	it("stamps the theme and preconnects without changing the body", async () => {
		const url = new URL("https://next.tangled.org/someone/repo");
		const request = new Request(url, { headers: { cookie: "theme=dark" } });
		const event = {
			url,
			route: { id: null },
			request,
			platform: undefined,
			locals: {},
			cookies: jar({})
		};
		const body =
			"<body><pre>%tangled.theme% %tangled.avatar% %tangled.camo%</pre></body></html>";
		const resolve = vi.fn(async (_: unknown, opts: ResolveOptions) => {
			const html = `<html%tangled.theme%><head><link href="%tangled.avatar%" /><link href="%tangled.camo%" /></head>${body}`;
			return new Response(await opts.transformPageChunk?.({ html, done: true }));
		});
		const res = await handle({ event, resolve } as unknown as Parameters<typeof handle>[0]);
		await expect(res.text()).resolves.toBe(
			`<html data-theme="dark"><head><link href="https://avatar.test" /><link href="https://camo.test" /></head>${body}`
		);
	});

	it("leaves the markers alone while prerendering, for a shed to fill", async () => {
		env.building = true;
		const url = new URL("https://next.tangled.org/_internal/busy");
		const event = {
			url,
			route: { id: null },
			request: new Request(url),
			platform: undefined,
			locals: {},
			cookies: jar({})
		};
		const html = '<html %tangled.theme%><link href="%tangled.avatar%" />';
		const resolve = vi.fn(async (_: unknown, opts: ResolveOptions) => {
			return new Response(await opts.transformPageChunk?.({ html, done: true }));
		});
		const res = await handle({ event, resolve } as unknown as Parameters<typeof handle>[0]);
		await expect(res.text()).resolves.toBe(html);
	});
});

describe("handle: metrics", () => {
	const inFlight = () => Number(points("svfe.http.in_flight")[0].asInt);

	it("counts a page under its route class and status, and lets the request go", async () => {
		const route = "/[handle]/[repo]/issues";
		const labels = { route_class: route, status_class: "2xx" };
		const before = total("svfe.http.requests", labels);
		const base = inFlight();
		const { res, resolve } = run("/alice/core/issues", undefined, route);
		resolve.mockImplementation(async () => {
			expect(inFlight()).toBe(base + 1);
			return new Response("page");
		});
		await res;
		expect(total("svfe.http.requests", labels)).toBe(before + 1);
		expect(inFlight()).toBe(base);
	});

	it("counts a thrown redirect with its own status", async () => {
		repos.resolveActor.mockResolvedValue({
			actor: { did: alice, handle: "tangled.org" },
			repo: { value: { declaration: { name: "core" } } }
		});
		const labels = { route_class: "unmatched", status_class: "3xx" };
		const before = total("svfe.http.requests", labels);
		const base = inFlight();
		const { res } = run(
			"/did:plc:j5hmlfdrwkvtxm7cjmu7j2is/issues",
			undefined,
			null,
			undefined,
			{
				isDataRequest: true
			}
		);
		await expect(res).rejects.toSatisfy(isRedirect);
		expect(total("svfe.http.requests", labels)).toBe(before + 1);
		expect(inFlight()).toBe(base);
	});

	it("counts a request that fails as a 500", async () => {
		const labels = { route_class: "/boom", status_class: "5xx" };
		const before = total("svfe.http.requests", labels);
		const { res, resolve } = run("/boom", undefined, "/boom");
		resolve.mockRejectedValue(new Error("boom"));
		await expect(res).rejects.toThrow("boom");
		expect(total("svfe.http.requests", labels)).toBe(before + 1);
	});
});

describe("handle: admission", () => {
	afterEach(() => {
		config.ssrMaxInFlight = 0;
		config.ssrHeavyMaxInFlight = 0;
	});

	// the slot goes back when the body is read, as bun reads it
	const status = async (res: Response | Promise<Response>) => {
		const out = await res;
		await out.text();
		return out.status;
	};

	// a page whose load hasn't answered yet, holding its slot
	const held = async (path: string, routeId: string) => {
		const { res, resolve } = run(path, undefined, routeId);
		let answer = () => {};
		resolve.mockImplementation(
			() =>
				new Promise<Response>((done) => {
					answer = () => done(new Response("page"));
				})
		);
		await vi.waitFor(() => expect(resolve).toHaveBeenCalled());
		return { res, answer: () => answer() };
	};

	it("lets every request in when no limit is set", async () => {
		const first = await held("/alice/core", "/[handle]/[repo]");
		const { res, resolve } = run("/alice/core/issues", undefined, "/[handle]/[repo]/issues");
		expect(await status(res)).toBe(200);
		expect(resolve).toHaveBeenCalled();
		first.answer();
		await status(first.res);
	});

	it("turns away a page past the limit with a 429 and serves the next once a slot frees", async () => {
		config.ssrMaxInFlight = 1;
		const before = total("svfe.http.shed", { gate: "page" });
		const first = await held("/alice/core", "/[handle]/[repo]");

		const shed = run("/alice/core/issues", undefined, "/[handle]/[repo]/issues");
		const out = await shed.res;
		expect([out.status, out.headers.get("retry-after")]).toEqual([429, "2"]);
		expect(shed.resolve).not.toHaveBeenCalled();
		expect(total("svfe.http.shed", { gate: "page" })).toBe(before + 1);

		first.answer();
		await status(first.res);
		const next = run("/alice/core/issues", undefined, "/[handle]/[repo]/issues");
		const served = await next.res;
		expect([served.status, await served.text()]).toEqual([200, "page"]);
	});

	describe("the 429 body", () => {
		const shed = async (headers?: HeadersInit) => {
			config.ssrMaxInFlight = 1;
			const first = await held("/alice/core", "/[handle]/[repo]");
			const out = await run(
				"/alice/core/issues",
				undefined,
				"/[handle]/[repo]/issues",
				headers
			).res;
			first.answer();
			await status(first.res);
			return out;
		};

		afterEach(() => {
			busy.html = undefined;
		});

		it("is the prerendered page for a browser, stamped for the request", async () => {
			busy.html = '<html lang="en" %tangled.theme%><link href="%tangled.avatar%">busy';
			const out = await shed({ accept: "text/html,*/*;q=0.8", cookie: "theme=ash" });
			expect([out.status, out.headers.get("retry-after")]).toEqual([429, "2"]);
			expect(out.headers.get("cache-control")).toBe("no-store");
			expect(out.headers.get("content-type")).toBe("text/html; charset=utf-8");
			expect(await out.text()).toBe(
				'<html lang="en"  data-theme="dark" data-palette-dark="ash"><link href="https://avatar.test">busy'
			);
		});

		it.each([
			["a caller that wants no html", { accept: "application/json" }],
			["a caller that names no type", undefined]
		])("stays one plain line for %s", async (_, headers) => {
			busy.html = "<html>busy</html>";
			const out = await shed(headers);
			expect(out.headers.get("content-type")).toBe("text/plain");
			expect(await out.text()).toBe("Tangled is busy right now. Try again in a moment.");
		});

		it("is plain text for a browser when the build has no page", async () => {
			const out = await shed({ accept: "text/html" });
			expect([out.status, out.headers.get("content-type")]).toEqual([429, "text/plain"]);
		});
	});

	it("keeps the slot until the page's body is done", async () => {
		config.ssrMaxInFlight = 1;
		let finish: () => void = () => {};
		const body = new ReadableStream<Uint8Array>({
			start(controller) {
				controller.enqueue(new TextEncoder().encode("head"));
				finish = () => controller.close();
			}
		});
		const { res, resolve } = run("/alice/core", undefined, "/[handle]/[repo]");
		resolve.mockResolvedValue(new Response(body));
		const streaming = (await res).text();

		expect(
			await status(run("/alice/core/pulls", undefined, "/[handle]/[repo]/pulls").res)
		).toBe(429);
		finish();
		await expect(streaming).resolves.toBe("head");
		expect(
			await status(run("/alice/core/pulls", undefined, "/[handle]/[repo]/pulls").res)
		).toBe(200);
	});

	it("gives heavy paths their own budget so pages still get in", async () => {
		config.ssrMaxInFlight = 4;
		config.ssrHeavyMaxInFlight = 1;
		const tree = "/[handle]/[repo]/tree/[ref]/[...path]";
		const first = await held(
			"/alice/core/tree/0123456789abcdef0123456789abcdef01234567/src",
			tree
		);

		const heavy = run(
			"/alice/core/blob/main/README.md",
			undefined,
			"/[handle]/[repo]/blob/[ref]/[...path]"
		);
		expect(await status(heavy.res)).toBe(429);
		expect(await status(run("/alice/core", undefined, "/[handle]/[repo]").res)).toBe(200);

		first.answer();
		await status(first.res);
	});

	it.each([
		["the probe", "/oauth-client-metadata.json", "/oauth-client-metadata.json"],
		["git", "/alice/core/info/refs", "/[handle]/[repo]/info/refs"],
		["an unmatched path", "/nowhere/at/all", null]
	])("never turns away %s", async (_, path, routeId) => {
		config.ssrMaxInFlight = 1;
		const first = await held("/alice/core", "/[handle]/[repo]");
		const { res, resolve } = run(path, undefined, routeId);
		expect(await status(res)).toBe(200);
		expect(resolve).toHaveBeenCalled();
		first.answer();
		await status(first.res);
	});

	it("frees the slot when the page throws", async () => {
		config.ssrMaxInFlight = 1;
		const { res, resolve } = run("/boom", undefined, "/boom");
		resolve.mockRejectedValue(new Error("boom"));
		await expect(res).rejects.toThrow("boom");
		expect(await status(run("/alice/core", undefined, "/[handle]/[repo]").res)).toBe(200);
	});
});

describe("handleFetch", () => {
	beforeEach(() => vi.useFakeTimers());
	afterEach(() => {
		vi.useRealTimers();
		config.upstreamTimeoutMs = 15_000;
	});

	const call = async (request: Request, fetch: (request: Request) => Promise<Response>) =>
		handleFetch({
			event: {
				cookies: jar({}),
				locals: {},
				url: new URL("https://next.tangled.org/"),
				request: new Request("https://next.tangled.org/")
			},
			request,
			fetch
		} as unknown as Parameters<typeof handleFetch>[0]);

	// keep each request alive because node holds an AbortSignal.any weakly
	const alive: Request[] = [];
	afterEach(() => {
		alive.length = 0;
	});

	const hanging = (request: Request) => {
		alive.push(request);
		return new Promise<Response>((_, reject) =>
			request.signal.addEventListener("abort", () => reject(request.signal.reason))
		);
	};

	it.each(["GET", "POST"])(
		"omits visitor cookies but keeps service auth on a cross-origin %s",
		async (method) => {
			const request = new Request("https://api.tangled.test/xrpc/x", {
				method,
				credentials: "include",
				headers: { cookie: "session=visitor", authorization: "Bearer service" },
				body: method === "POST" ? "payload" : undefined
			});
			await call(request, async (upstream) => {
				expect(upstream.credentials).toBe("omit");
				expect(upstream.headers.has("cookie")).toBe(false);
				expect(upstream.headers.get("authorization")).toBe("Bearer service");
				if (method === "POST") expect(await upstream.text()).toBe("payload");
				return new Response();
			});
		}
	);

	it("keeps same-origin credentials", async () => {
		const request = new Request("https://next.tangled.org/internal", {
			credentials: "include",
			headers: { cookie: "session=visitor" }
		});
		await call(request, async (internal) => {
			expect(internal.credentials).toBe("include");
			expect(internal.headers.get("cookie")).toBe("session=visitor");
			return new Response();
		});
	});

	it("gives up on a get that has no answer in time", async () => {
		const out = call(new Request("https://bobbin.test/xrpc/x"), hanging);
		const failed = expect(out).rejects.toThrow();
		await vi.advanceTimersByTimeAsync(15_000);
		await failed;
		expect(console.warn).toHaveBeenCalledWith(
			"[hooks.server] bobbin.test/xrpc/x gave no answer in 15000 ms"
		);
	});

	it("counts an answer, a failure and a give up as different outcomes", async () => {
		const outcome = (name: string, status_class: string) =>
			total("svfe.upstream.requests", { outcome: name, status_class });
		const before = [outcome("ok", "5xx"), outcome("error", "none"), outcome("timeout", "none")];
		await call(
			new Request("https://knot.test/x"),
			async () => new Response("", { status: 503 })
		);
		await expect(
			call(new Request("https://knot.test/x"), async () => Promise.reject(new Error("reset")))
		).rejects.toThrow("reset");
		const out = call(new Request("https://bobbin.test/xrpc/x"), hanging);
		const failed = expect(out).rejects.toThrow();
		await vi.advanceTimersByTimeAsync(15_000);
		await failed;
		expect([
			outcome("ok", "5xx"),
			outcome("error", "none"),
			outcome("timeout", "none")
		]).toEqual(before.map((n) => n + 1));
	});

	it("leaves a body that is still streaming once the headers came", async () => {
		let signal: AbortSignal | undefined;
		const out = await call(new Request("https://bobbin.test/xrpc/x"), async (request) => {
			signal = request.signal;
			return new Response("ok");
		});
		await vi.advanceTimersByTimeAsync(60_000);
		expect(signal?.aborted).toBe(false);
		expect(await out.text()).toBe("ok");
	});

	it("doesn't bound a push or clone post", async () => {
		const out = call(
			new Request("https://knot.test/git-receive-pack", { method: "POST" }),
			hanging
		);
		let settled = false;
		void out.then(
			() => (settled = true),
			() => (settled = true)
		);
		await vi.advanceTimersByTimeAsync(60_000);
		expect(settled).toBe(false);
	});

	it("waits as long as it takes when the timeout is 0", async () => {
		config.upstreamTimeoutMs = 0;
		const out = call(new Request("https://bobbin.test/xrpc/x"), hanging);
		let settled = false;
		void out.then(
			() => (settled = true),
			() => (settled = true)
		);
		await vi.advanceTimersByTimeAsync(60_000);
		expect(settled).toBe(false);
	});
});

const signedIn = (viewer: string, current = viewer) =>
	jar({ "__Host-tangled.viewer": viewerJwt(viewer), "__Host-tangled.currentDid": current });

describe("the viewer cookie", () => {
	const page = new URL("https://next.tangled.org/");
	const sent = async (request: Request, cookies: ReturnType<typeof jar>) => {
		const fetch = vi.fn(async (_: Request) => new Response("ok"));
		await handleFetch({
			event: { cookies, locals: {}, url: page, request: new Request(page) },
			request,
			fetch
		} as unknown as Parameters<typeof handleFetch>[0]);
		return fetch.mock.calls[0][0].headers.get("x-tangled-viewer");
	};
	it("goes to bobbin as a header", async () => {
		const request = new Request("https://bobbin.test/xrpc/x");
		expect(await sent(request, signedIn(alice))).toBe(viewerJwt(alice));
	});

	it("goes nowhere but bobbin", async () => {
		const request = new Request("https://knot.test/xrpc/x");
		expect(await sent(request, signedIn(alice))).toBeNull();
	});

	describe("on a subdomain of the page's host", () => {
		afterEach(() => {
			config.bobbinUrl = "https://bobbin.test";
			vi.unstubAllGlobals();
		});

		const sentBy = async (bobbinUrl: string) => {
			config.bobbinUrl = bobbinUrl;
			const kit = vi.fn(async (_: Request) => new Response("ok"));
			const platform = vi.fn(async (_: Request) => new Response("ok"));
			vi.stubGlobal("fetch", platform);
			await handleFetch({
				event: {
					cookies: signedIn(alice),
					locals: {},
					url: new URL("https://tangled.test/"),
					request: new Request("https://tangled.test/")
				},
				request: new Request(`${bobbinUrl}/xrpc/x`),
				fetch: kit
			} as unknown as Parameters<typeof handleFetch>[0]);
			return kit.mock.calls.length > 0 ? "kit" : "platform";
		};

		it("bypasses kit's fetch only on a subdomain of the page's host", async () => {
			expect(await sentBy("https://api.tangled.test")).toBe("platform");
			expect(await sentBy("https://bobbin.test")).toBe("kit");
			expect(await sentBy("https://tangled.test")).toBe("kit");
		});
	});

	it.each([false, true])("keeps public fetches anonymous (spindle: %s)", async (spindle) => {
		const event = {
			cookies: signedIn(alice),
			locals: {},
			url: page,
			request: new Request(page, { headers: { cookie: "page-session=alice" } })
		};
		const sibling = `https://files.${page.hostname}`;
		const outbound = vi.fn(async (request: Request) => {
			if (!spindle && new URL(request.url).origin === sibling)
				return Response.redirect(`${config.bobbinUrl}/xrpc/x`);
			return new Response("ok");
		});
		const platform = vi.fn(outbound);
		vi.stubGlobal("fetch", platform);
		const fetch: Fetch = async (input, init) =>
			handleFetch({
				event,
				request: input instanceof Request ? input : new Request(input, init),
				fetch: (request: Request) => {
					// kit forwards the page's cookies to its own subdomains by default
					const forwarded = new Request(request);
					if (new URL(request.url).origin === sibling)
						forwarded.headers.set("cookie", event.request.headers.get("cookie")!);
					return outbound(forwarded);
				}
			} as unknown as Parameters<typeof handleFetch>[0]);
		const authorization = spindle ? "Bearer spindle-token" : null;
		if (spindle) {
			const read = publicOnly(fetch, false);
			for (const origin of [sibling, config.bobbinUrl])
				await read(`${origin}/xrpc/x`, { headers: { authorization: authorization! } });
		} else {
			await fetchPublic(fetch, `${sibling}/blob`, {}, false);
		}
		expect(outbound).toHaveBeenCalledTimes(2);
		expect(
			outbound.mock.calls.map(([request]) => [
				request.headers.get("cookie"),
				request.headers.get("x-tangled-viewer"),
				request.headers.get("authorization")
			])
		).toEqual([
			[null, null, authorization],
			[null, null, authorization]
		]);
		expect(platform).toHaveBeenCalledTimes(2);
	});

	it("keeps a post's body", async () => {
		const fetch = vi.fn(async (request: Request) => new Response(await request.text()));
		const request = new Request("https://bobbin.test/xrpc/x", { method: "POST", body: "hi" });
		const out = await handleFetch({
			event: {
				cookies: signedIn(alice),
				locals: {},
				url: new URL("https://next.tangled.org/"),
				request: new Request("https://next.tangled.org/")
			},
			request,
			fetch
		} as unknown as Parameters<typeof handleFetch>[0]);
		await expect(out.text()).resolves.toBe("hi");
	});

	describe("through the bobbin binding", () => {
		const proxied = async (cookies: ReturnType<typeof jar>, headers?: HeadersInit) => {
			const binding = vi.fn(async (_: Request) => new Response("bound"));
			const url = new URL("https://next.tangled.org/xrpc/x");
			const event = {
				url,
				route: { id: null },
				cookies,
				locals: {},
				request: new Request(url, { headers }),
				platform: { env: { BOBBIN: { fetch: binding } } }
			};
			await handle({ event, resolve: vi.fn() } as unknown as Parameters<typeof handle>[0]);
			return binding.mock.calls[0][0].headers.get("x-tangled-viewer");
		};

		it("never forwards viewer auth from a browser call or header", async () => {
			expect(await proxied(signedIn(alice))).toBeNull();
			expect(await proxied(jar({}), { "x-tangled-viewer": viewerJwt(bob) })).toBeNull();
		});
	});
});

describe("caching a response that went to bobbin as the viewer", () => {
	const noStore = () => new Response("{}", { headers: { "cache-control": "no-store" } });

	const render = async (
		cookies: ReturnType<typeof jar>,
		answer: () => Response,
		{ upstream = "https://bobbin.test/xrpc/x", own }: { upstream?: string; own?: string } = {}
	) => {
		const url = new URL("https://next.tangled.org/alice/secret");
		const event = { url, route: { id: null }, cookies, locals: {}, request: new Request(url) };
		const resolve = vi.fn(async () => {
			await handleFetch({
				event,
				request: new Request(upstream),
				fetch: async () => answer()
			} as unknown as Parameters<typeof handleFetch>[0]);
			return new Response("page", own ? { headers: { "cache-control": own } } : {});
		});
		const res = await handle({ event, resolve } as unknown as Parameters<typeof handle>[0]);
		return res.headers.get("cache-control");
	};

	it("keeps a signed-in page private before any bobbin call has gone out", async () => {
		const url = new URL("https://next.tangled.org/alice/secret");
		const event = {
			url,
			route: { id: null },
			cookies: signedIn(alice),
			locals: {},
			request: new Request(url)
		};
		const resolve = vi.fn(async () => new Response("page"));
		const res = await handle({ event, resolve } as unknown as Parameters<typeof handle>[0]);
		expect(res.headers.get("cache-control")).toBe("private, no-store");
	});

	it("leaves a signed-out page alone", async () => {
		expect(await render(jar({}), () => new Response("{}"))).toBeNull();
	});

	it("leaves a route's own caching when bobbin didn't say no-store", async () => {
		const own = "public, max-age=60";
		expect(await render(signedIn(alice), () => new Response("{}"), { own })).toBe(own);
	});

	it("overrides a route's own caching when bobbin says no-store or private", async () => {
		const own = "public, max-age=86400";
		const personal = () => new Response("{}", { headers: { "cache-control": "private" } });
		expect(await render(signedIn(alice), noStore, { own })).toBe("private, no-store");
		expect(await render(signedIn(alice), personal, { own })).toBe("private, no-store");
	});

	it("doesn't count a no-store from somewhere else", async () => {
		const own = "public, max-age=60";
		const upstream = "https://knot.test/xrpc/x";
		expect(await render(signedIn(alice), noStore, { upstream, own })).toBe(own);
	});
});

// self-signed for 127.0.0.1, only ever served inside this test
const TEST_CERT = `-----BEGIN CERTIFICATE-----
MIIBmzCCAUGgAwIBAgIUfes5w7WyBUNKaPeKwxWOEvao70IwCgYIKoZIzj0EAwIw
FDESMBAGA1UEAwwJbG9jYWxob3N0MCAXDTI2MTAyOTIyMzEzNVoYDzIxMjYxMDA1
MjIzMTM1WjAUMRIwEAYDVQQDDAlsb2NhbGhvc3QwWTATBgcqhkjOPQIBBggqhkjO
PQMBBwNCAASIWcZ5H+k949hDyfpHuWzsHPhx29HL/vLL0G7DMGPIDZ2A00D/Dkl6
1xoFynaNvcMkGTCDSTniIg1R3XIAbSuWo28wbTAdBgNVHQ4EFgQU0cTqOs5nXWSo
m1T+lGfPXCk7HMwwHwYDVR0jBBgwFoAU0cTqOs5nXWSom1T+lGfPXCk7HMwwDwYD
VR0TAQH/BAUwAwEB/zAaBgNVHREEEzARgglsb2NhbGhvc3SHBH8AAAEwCgYIKoZI
zj0EAwIDSAAwRQIgIeV3oKSwakMNd+bG3H3XCAU9cJeX6B/t9yoOJd6pWPYCIQCA
bgl5XnEX5+i6Sa42SS3HW4bY+vz6nFDK2lDu2MLI8w==
-----END CERTIFICATE-----`;
const TEST_KEY = `-----BEGIN PRIVATE KEY-----
MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgoxzF7/Ony88kSNqq
Ap1tbQjKUE2/fYeUqDlFVUBzXeuhRANCAASIWcZ5H+k949hDyfpHuWzsHPhx29HL
/vLL0G7DMGPIDZ2A00D/Dkl61xoFynaNvcMkGTCDSTniIg1R3XIAbSuW
-----END PRIVATE KEY-----`;

describe("upstreamPool", () => {
	const ourOrigin = (port: number) => `https://127.0.0.1:${port}`;

	// counts connections and the most requests one connection carried at once
	const h2Server = async () => {
		const sessions = new Map<Http2Session, number>();
		let most = 0;
		const server = createSecureServer({ cert: TEST_CERT, key: TEST_KEY }, (req, res) => {
			const session = req.stream.session!;
			const now = (sessions.get(session) ?? 0) + 1;
			sessions.set(session, now);
			most = Math.max(most, now);
			setTimeout(() => {
				sessions.set(session, sessions.get(session)! - 1);
				res.end("ok");
			}, 50);
		});
		await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
		const port = (server.address() as AddressInfo).port;
		return {
			port,
			stats: () => ({ connections: sessions.size, most }),
			close: () => server.close()
		};
	};

	const burst = async (agent: Agent, url: string, count: number) => {
		const out = await Promise.all(
			Array.from({ length: count }, () =>
				undiciFetch(url, { dispatcher: agent }).then((res) => res.text())
			)
		);
		expect(out.every((body) => body === "ok")).toBe(true);
	};

	const agentFor = (ours: string[]) =>
		new Agent({ factory: upstreamPool(new Set(ours)), connect: { rejectUnauthorized: false } });

	// a cold burst still opens a connection per request, since none knows it got http/2 yet
	it("spreads an http/2 host that isn't ours over streams once it's connected", async () => {
		const server = await h2Server();
		const agent = agentFor([]);
		try {
			await burst(agent, ourOrigin(server.port), 1);
			await burst(agent, ourOrigin(server.port), 50);
			expect(server.stats().connections).toBe(1);
			expect(server.stats().most).toBeGreaterThan(1);
		} finally {
			await agent.close();
			server.close();
		}
	});

	it("keeps our own services to a few http/2 connections", async () => {
		const server = await h2Server();
		const agent = agentFor([ourOrigin(server.port)]);
		try {
			await burst(agent, ourOrigin(server.port), 300);
			expect(server.stats().connections).toBeLessThanOrEqual(8);
		} finally {
			await agent.close();
			server.close();
		}
	});
});

describe("handle: pinned commit robots header", () => {
	const sha = "a".repeat(40);
	const sha256 = "b".repeat(64);

	it.each([
		`/alice.test/core/blob/${sha}/README.md`,
		`/alice.test/core/blob/${sha256}/src/main.rs`,
		`/alice.test/core/tree/${sha}/src`,
		`/alice.test/core/raw/${sha}/README.md`,
		`/alice.test/core/commit/${sha}`,
		`/alice.test/core/commit/${sha}.diff`,
		`/alice.test/core/commits/${sha}`,
		`/alice.test/core/history/${sha}/README.md`
	])("marks %s noindex, nofollow", async (path) => {
		const out = await run(path).res;
		expect(out.headers.get("x-robots-tag")).toBe("noindex, nofollow");
	});

	it.each([
		"/alice.test/core",
		"/alice.test/core/blob/main/README.md",
		"/alice.test/core/blob/v1.0.0/README.md",
		"/alice.test/core/tree/main/src",
		"/alice.test/core/issues/123"
	])("leaves %s indexable", async (path) => {
		const out = await run(path).res;
		expect(out.headers.get("x-robots-tag")).toBeNull();
	});
});
