import { describe, expect, it } from "vitest";
import {
	fetchSearchMetrics,
	parseServiceAccount,
	reportWindows,
	signJwt,
	summarize,
	type ServiceAccount
} from "../src/gsc";
import { buildDiscordEmbed, sendWeeklySeoReport, type EndpointProbe } from "../src/report";

const NOW = new Date("2026-09-14T12:00:00Z");

function b64urlDecode(s: string): Uint8Array {
	const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/"));
	return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}

async function testAccount(): Promise<{ sa: ServiceAccount; publicKey: CryptoKey }> {
	const pair = (await crypto.subtle.generateKey(
		{ name: "RSASSA-PKCS1-v1_5", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" },
		true,
		["sign", "verify"]
	)) as CryptoKeyPair;
	const der = new Uint8Array((await crypto.subtle.exportKey("pkcs8", pair.privateKey)) as ArrayBuffer);
	const b64 = btoa(String.fromCharCode(...der));
	const pem = `-----BEGIN PRIVATE KEY-----\n${b64.match(/.{1,64}/g)!.join("\n")}\n-----END PRIVATE KEY-----\n`;
	return {
		sa: { client_email: "seo-reporter-next@example.iam.gserviceaccount.com", private_key: pem },
		publicKey: pair.publicKey
	};
}

const row = (clicks: number, impressions: number, ctr: number, position: number, query?: string) => ({
	...(query ? { keys: [query] } : {}),
	clicks,
	impressions,
	ctr,
	position
});

// a stand-in for google: hands out a token and answers each search analytics query by its dates
function fakeGoogle(rows: { current: unknown[]; previous: unknown[]; top: unknown[] }) {
	const calls: { url: string; init?: RequestInit }[] = [];
	const windows = reportWindows(NOW);
	const fetchImpl = (async (input: RequestInfo | URL, init?: RequestInit) => {
		const url = String(input);
		calls.push({ url, init });
		if (url === "https://oauth2.googleapis.com/token") {
			return Response.json({ access_token: "ya29.test", expires_in: 3600 });
		}
		if (url.includes("/searchAnalytics/query")) {
			const body = JSON.parse(String(init?.body));
			const which = body.dimensions ? "top" : body.startDate === windows.current.startDate ? "current" : "previous";
			return Response.json({ rows: rows[which as keyof typeof rows] });
		}
		return new Response("ok");
	}) as typeof fetch;
	return { fetchImpl, calls };
}

describe("service account", () => {
	it("needs client_email and private_key", () => {
		expect(() => parseServiceAccount("nope")).toThrow("isn't json");
		expect(() => parseServiceAccount('{"client_email":"a"}')).toThrow("private_key");
		expect(parseServiceAccount('{"client_email":"a","private_key":"k","type":"service_account"}')).toEqual({
			client_email: "a",
			private_key: "k",
			token_uri: undefined
		});
	});

	it("signs a jwt google will take", async () => {
		const { sa, publicKey } = await testAccount();
		const jwt = await signJwt(sa, NOW);
		const [header, claims, sig] = jwt.split(".");

		expect(JSON.parse(new TextDecoder().decode(b64urlDecode(header)))).toEqual({ alg: "RS256", typ: "JWT" });
		const iat = Math.floor(NOW.getTime() / 1000);
		expect(JSON.parse(new TextDecoder().decode(b64urlDecode(claims)))).toEqual({
			iss: sa.client_email,
			scope: "https://www.googleapis.com/auth/webmasters.readonly",
			aud: "https://oauth2.googleapis.com/token",
			iat,
			exp: iat + 3600
		});
		const ok = await crypto.subtle.verify(
			"RSASSA-PKCS1-v1_5",
			publicKey,
			b64urlDecode(sig),
			new TextEncoder().encode(`${header}.${claims}`)
		);
		expect(ok).toBe(true);
	});
});

describe("search console", () => {
	it("compares the last finished week with the one before", () => {
		expect(reportWindows(NOW)).toEqual({
			current: { startDate: "2026-09-05", endDate: "2026-09-11" },
			previous: { startDate: "2026-08-29", endDate: "2026-09-04" }
		});
	});

	it("summarizes totals and deltas", () => {
		const data = summarize(
			[row(150, 6000, 0.025, 10.24)],
			[row(100, 5000, 0.02, 12.5)],
			[row(40, 900, 0.044, 2.3, "tangled git")]
		);
		expect(data).toEqual({
			clicks: 150,
			clicksDeltaPercent: 50,
			impressions: 6000,
			impressionsDeltaPercent: 20,
			ctrPercent: 2.5,
			averagePosition: 10.2,
			positionDelta: 2.3,
			topQueries: [{ query: "tangled git", clicks: 40, impressions: 900, position: 2.3 }]
		});
	});

	it("reads an empty week as zeros instead of failing", () => {
		const data = summarize([], [], []);
		expect(data.clicks).toBe(0);
		expect(data.clicksDeltaPercent).toBe(0);
		expect(data.positionDelta).toBe(0);
		expect(data.topQueries).toEqual([]);
	});

	it("authenticates and queries the property", async () => {
		const { sa } = await testAccount();
		const google = fakeGoogle({
			current: [row(10, 100, 0.1, 5)],
			previous: [row(5, 50, 0.1, 6)],
			top: [row(3, 20, 0.15, 1.5, "stacked prs")]
		});
		const data = await fetchSearchMetrics(JSON.stringify(sa), "https://next.tangled.org/", google.fetchImpl, NOW);

		expect(data.clicks).toBe(10);
		expect(data.clicksDeltaPercent).toBe(100);
		expect(data.topQueries[0].query).toBe("stacked prs");

		const token = google.calls[0];
		expect(token.url).toBe("https://oauth2.googleapis.com/token");
		const form = new URLSearchParams(String(token.init?.body));
		expect(form.get("grant_type")).toBe("urn:ietf:params:oauth:grant-type:jwt-bearer");
		expect(form.get("assertion")?.split(".")).toHaveLength(3);

		const queries = google.calls.slice(1);
		expect(queries).toHaveLength(3);
		for (const q of queries) {
			expect(q.url).toBe(
				"https://www.googleapis.com/webmasters/v3/sites/https%3A%2F%2Fnext.tangled.org%2F/searchAnalytics/query"
			);
			expect(new Headers(q.init?.headers).get("authorization")).toBe("Bearer ya29.test");
		}
		expect(JSON.parse(String(queries[2].init?.body))).toEqual({
			startDate: "2026-09-05",
			endDate: "2026-09-11",
			dimensions: ["query"],
			rowLimit: 5
		});
	});
});

describe("report", () => {
	const probes: EndpointProbe[] = [
		{ name: "robots.txt", url: "https://next.tangled.org/robots.txt", ok: true, status: 200, detail: "ok" },
		{ name: "sitemap.xml", url: "https://next.tangled.org/sitemap.xml", ok: false, status: 503, detail: "http 503" }
	];

	it("goes red when an endpoint is down and says why search is missing", () => {
		const payload = buildDiscordEmbed(probes, null, "search console failed: http 403");
		const embed = payload.embeds[0];
		expect(embed.color).toBe(0xef4444);
		expect(embed.fields[0]).toEqual({ name: "search performance", value: "search console failed: http 403" });
		expect(embed.fields.at(-1)?.value).toBe("robots.txt: ok\nsitemap.xml: http 503");
	});

	it("renders search numbers", () => {
		const search = summarize([row(1500, 52000, 0.029, 11.8)], [row(1000, 40000, 0.025, 12.4)], [
			row(300, 8000, 0.04, 3.21, "stacked pull requests")
		]);
		const payload = buildDiscordEmbed([probes[0]], search);
		const [perf, top] = payload.embeds[0].fields;
		expect(payload.embeds[0].color).toBe(0x10b981);
		expect(perf.name).toBe("search performance");
		expect(perf.value).toContain("(+50% wow)");
		expect(perf.value).toContain("position: 11.8 (+0.6)");
		expect(top.value).toBe("1. stacked pull requests (#3.2, 300 clicks)");
	});

	it("posts real search numbers to discord", async () => {
		const { sa } = await testAccount();
		const google = fakeGoogle({ current: [row(10, 100, 0.1, 5)], previous: [], top: [] });
		const res = await sendWeeklySeoReport(
			{
				BASE_URL: "https://next.tangled.org",
				DISCORD_WEBHOOK_URL: "https://discord.test/hook",
				GSC_SERVICE_ACCOUNT: JSON.stringify(sa)
			},
			{ fetchImpl: google.fetchImpl, now: NOW }
		);
		expect(res.ok).toBe(true);
		const posted = google.calls.find((c) => c.url === "https://discord.test/hook");
		const body = JSON.parse(String(posted?.init?.body));
		expect(body.embeds[0].fields[0].value).toContain("clicks: 10");
		expect(google.calls.some((c) => c.url.includes("sites/https%3A%2F%2Fnext.tangled.org%2F/"))).toBe(true);
	});

	it("keeps going when search console fails", async () => {
		const fetchImpl = (async (input: RequestInfo | URL) =>
			String(input).includes("oauth2") ? new Response("denied", { status: 401 }) : new Response("ok")) as typeof fetch;
		const { sa } = await testAccount();
		const res = await sendWeeklySeoReport({ GSC_SERVICE_ACCOUNT: JSON.stringify(sa) }, { dryRun: true, fetchImpl });
		expect(res.payload.embeds[0].fields[0].value).toBe("search console failed: gsc token: http 401 denied");
	});

	it("never shows mock numbers unless asked", async () => {
		const fetchImpl = (async () => new Response("ok")) as typeof fetch;
		const plain = await sendWeeklySeoReport({}, { dryRun: true, fetchImpl });
		expect(plain.payload.embeds[0].fields[0].value).toBe("search console isn't set up");
		const mock = await sendWeeklySeoReport({}, { dryRun: true, mockGsc: true, fetchImpl });
		expect(mock.payload.embeds[0].fields[0].name).toBe("search performance (dry run)");
	});
});
