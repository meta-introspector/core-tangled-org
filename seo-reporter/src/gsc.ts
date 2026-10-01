export interface ServiceAccount {
	client_email: string;
	private_key: string;
	token_uri?: string;
}

export interface GscMetric {
	query: string;
	clicks: number;
	impressions: number;
	position: number;
}

export interface GscReportData {
	clicks: number;
	clicksDeltaPercent: number;
	impressions: number;
	impressionsDeltaPercent: number;
	ctrPercent: number;
	averagePosition: number;
	positionDelta: number;
	topQueries: GscMetric[];
	isMock?: boolean;
}

export interface DateRange {
	startDate: string;
	endDate: string;
}

interface SearchAnalyticsRow {
	keys?: string[];
	clicks: number;
	impressions: number;
	ctr: number;
	position: number;
}

const TOKEN_URL = "https://oauth2.googleapis.com/token";
const SCOPE = "https://www.googleapis.com/auth/webmasters.readonly";
const API = "https://www.googleapis.com/webmasters/v3";

// search console only has final numbers for a few days back, so newer days would read as a drop
const LAG_DAYS = 3;
const DAY_MS = 86_400_000;

export function parseServiceAccount(raw: string): ServiceAccount {
	let sa: Partial<ServiceAccount>;
	try {
		sa = JSON.parse(raw);
	} catch {
		throw new Error("GSC_SERVICE_ACCOUNT isn't json");
	}
	if (!sa.client_email || !sa.private_key) {
		throw new Error("GSC_SERVICE_ACCOUNT needs client_email and private_key");
	}
	return { client_email: sa.client_email, private_key: sa.private_key, token_uri: sa.token_uri };
}

function base64url(data: ArrayBuffer | Uint8Array | string): string {
	const bytes = typeof data === "string" ? new TextEncoder().encode(data) : new Uint8Array(data);
	let bin = "";
	for (const b of bytes) bin += String.fromCharCode(b);
	return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function pemToDer(pem: string): ArrayBuffer {
	const body = pem.replace(/-----(BEGIN|END) PRIVATE KEY-----/g, "").replace(/\s+/g, "");
	const bin = atob(body);
	const der = new Uint8Array(bin.length);
	for (let i = 0; i < bin.length; i++) der[i] = bin.charCodeAt(i);
	return der.buffer;
}

export async function signJwt(sa: ServiceAccount, now: Date): Promise<string> {
	const iat = Math.floor(now.getTime() / 1000);
	const header = base64url(JSON.stringify({ alg: "RS256", typ: "JWT" }));
	const claims = base64url(
		JSON.stringify({
			iss: sa.client_email,
			scope: SCOPE,
			aud: sa.token_uri || TOKEN_URL,
			iat,
			exp: iat + 3600
		})
	);
	const key = await crypto.subtle.importKey(
		"pkcs8",
		pemToDer(sa.private_key),
		{ name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" },
		false,
		["sign"]
	);
	const unsigned = `${header}.${claims}`;
	const sig = await crypto.subtle.sign("RSASSA-PKCS1-v1_5", key, new TextEncoder().encode(unsigned));
	return `${unsigned}.${base64url(sig)}`;
}

// discord drops a field over 1024 characters, and google's errors can be long
async function errorBody(res: Response): Promise<string> {
	return (await res.text()).slice(0, 300);
}

export async function getAccessToken(
	sa: ServiceAccount,
	fetchImpl: typeof fetch,
	now: Date
): Promise<string> {
	const res = await fetchImpl(sa.token_uri || TOKEN_URL, {
		method: "POST",
		headers: { "content-type": "application/x-www-form-urlencoded" },
		body: new URLSearchParams({
			grant_type: "urn:ietf:params:oauth:grant-type:jwt-bearer",
			assertion: await signJwt(sa, now)
		})
	});
	if (!res.ok) {
		throw new Error(`gsc token: http ${res.status} ${await errorBody(res)}`);
	}
	const body = (await res.json()) as { access_token?: string };
	if (!body.access_token) throw new Error("gsc token: no access_token in response");
	return body.access_token;
}

function isoDay(ms: number): string {
	return new Date(ms).toISOString().slice(0, 10);
}

// the last full week search console has, and the week before it
export function reportWindows(now: Date): { current: DateRange; previous: DateRange } {
	const end = Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()) - LAG_DAYS * DAY_MS;
	return {
		current: { startDate: isoDay(end - 6 * DAY_MS), endDate: isoDay(end) },
		previous: { startDate: isoDay(end - 13 * DAY_MS), endDate: isoDay(end - 7 * DAY_MS) }
	};
}

async function querySearchAnalytics(
	siteUrl: string,
	token: string,
	body: DateRange & { dimensions?: string[]; rowLimit?: number },
	fetchImpl: typeof fetch
): Promise<SearchAnalyticsRow[]> {
	const res = await fetchImpl(`${API}/sites/${encodeURIComponent(siteUrl)}/searchAnalytics/query`, {
		method: "POST",
		headers: { authorization: `Bearer ${token}`, "content-type": "application/json" },
		body: JSON.stringify(body)
	});
	if (!res.ok) {
		throw new Error(`gsc query: http ${res.status} ${await errorBody(res)}`);
	}
	const data = (await res.json()) as { rows?: SearchAnalyticsRow[] };
	return data.rows ?? [];
}

const round1 = (n: number) => Math.round(n * 10) / 10;

function deltaPercent(current: number, previous: number): number {
	return previous === 0 ? 0 : round1(((current - previous) / previous) * 100);
}

// a query without dimensions comes back as one row of totals, or no rows at all for an empty week
export function summarize(
	current: SearchAnalyticsRow[],
	previous: SearchAnalyticsRow[],
	topQueries: SearchAnalyticsRow[]
): GscReportData {
	const empty = { clicks: 0, impressions: 0, ctr: 0, position: 0 };
	const cur = current[0] ?? empty;
	const prev = previous[0] ?? empty;
	return {
		clicks: cur.clicks,
		clicksDeltaPercent: deltaPercent(cur.clicks, prev.clicks),
		impressions: cur.impressions,
		impressionsDeltaPercent: deltaPercent(cur.impressions, prev.impressions),
		ctrPercent: round1(cur.ctr * 100),
		averagePosition: round1(cur.position),
		// a smaller position is better, so this is positive when we climbed
		positionDelta: prev.position === 0 || cur.position === 0 ? 0 : round1(prev.position - cur.position),
		topQueries: topQueries.map((r) => ({
			query: r.keys?.[0] ?? "",
			clicks: r.clicks,
			impressions: r.impressions,
			position: r.position
		}))
	};
}

export async function fetchSearchMetrics(
	rawServiceAccount: string,
	siteUrl: string,
	fetchImpl: typeof fetch = fetch,
	now = new Date()
): Promise<GscReportData> {
	const sa = parseServiceAccount(rawServiceAccount);
	const token = await getAccessToken(sa, fetchImpl, now);
	const { current, previous } = reportWindows(now);
	const [cur, prev, top] = await Promise.all([
		querySearchAnalytics(siteUrl, token, current, fetchImpl),
		querySearchAnalytics(siteUrl, token, previous, fetchImpl),
		querySearchAnalytics(siteUrl, token, { ...current, dimensions: ["query"], rowLimit: 5 }, fetchImpl)
	]);
	return summarize(cur, prev, top);
}
