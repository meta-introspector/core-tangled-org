import { fetchSearchMetrics, type GscReportData } from "./gsc";

export type { GscMetric, GscReportData } from "./gsc";

export interface Env {
	BASE_URL?: string;
	DISCORD_WEBHOOK_URL?: string;
	// the service account key json, as google hands it out
	GSC_SERVICE_ACCOUNT?: string;
	// the search console property, e.g. sc-domain:tangled.org. defaults to BASE_URL as a url prefix property
	GSC_SITE_URL?: string;
}

export interface EndpointProbe {
	name: string;
	url: string;
	ok: boolean;
	status: number;
	detail: string;
}

export interface DiscordEmbed {
	title: string;
	color: number;
	fields: { name: string; value: string; inline?: boolean }[];
	footer: { text: string };
	timestamp: string;
}

export interface DiscordWebhookPayload {
	username: string;
	avatar_url?: string;
	embeds: DiscordEmbed[];
}

export function getMockSearchMetrics(): GscReportData {
	return {
		clicks: 1420,
		clicksDeltaPercent: 18.4,
		impressions: 52400,
		impressionsDeltaPercent: 32.1,
		ctrPercent: 2.7,
		averagePosition: 11.8,
		positionDelta: 2.4,
		isMock: true,
		topQueries: [
			{ query: "stacked pull requests", clicks: 340, impressions: 8200, position: 3.2 },
			{ query: "atproto git repo", clicks: 280, impressions: 6400, position: 1.8 },
			{ query: "jujutsu code review", clicks: 210, impressions: 5100, position: 4.1 },
			{ query: "git collaboration tangled", clicks: 195, impressions: 4300, position: 2.0 },
			{ query: "self-hosted knot git", clicks: 140, impressions: 3800, position: 4.9 }
		]
	};
}

export async function probeEndpoints(
	baseUrl = "https://tangled.org",
	fetchImpl: typeof fetch = fetch
): Promise<EndpointProbe[]> {
	const cleanBase = baseUrl.replace(/\/+$/, "");
	const targets = [
		{ name: "robots.txt", path: "/robots.txt", expectedStatus: 200 },
		{ name: "llms.txt", path: "/llms.txt", expectedStatus: 200 },
		{ name: "sitemap.xml", path: "/sitemap.xml", expectedStatus: 200 },
		{ name: "indexnow", path: "/d76fae270607bfc761b35c14f3182c9e.txt", expectedStatus: 200 }
	];

	const results: EndpointProbe[] = [];
	for (const t of targets) {
		const url = `${cleanBase}${t.path}?_t=${Date.now()}`;
		try {
			const res = await fetchImpl(url, { headers: { "user-agent": "tangled-seo-monitor/1.0" } });
			results.push({
				name: t.name,
				url: `${cleanBase}${t.path}`,
				ok: res.status === t.expectedStatus,
				status: res.status,
				detail: res.status === t.expectedStatus ? "ok" : `http ${res.status}`
			});
		} catch (err: any) {
			results.push({
				name: t.name,
				url: `${cleanBase}${t.path}`,
				ok: false,
				status: 0,
				detail: err?.message || "unreachable"
			});
		}
	}
	return results;
}

export function buildDiscordEmbed(
	probes: EndpointProbe[],
	search: GscReportData | null,
	searchNote = "search console isn't set up"
): DiscordWebhookPayload {
	const allProbesOk = probes.every((p) => p.ok);
	const color = allProbesOk ? 0x10b981 : 0xef4444;
	const fields: { name: string; value: string; inline?: boolean }[] = [];

	if (search) {
		const deltaSign = search.clicksDeltaPercent >= 0 ? "+" : "";
		const posArrow = search.positionDelta >= 0 ? "+" : "-";
		const mockSuffix = search.isMock ? " (dry run)" : "";

		fields.push({
			name: `search performance${mockSuffix}`,
			value: [
				`clicks: ${search.clicks.toLocaleString()} (${deltaSign}${search.clicksDeltaPercent}% wow)`,
				`impressions: ${search.impressions.toLocaleString()} (${search.impressionsDeltaPercent >= 0 ? "+" : ""}${search.impressionsDeltaPercent}% wow)`,
				`position: ${search.averagePosition} (${posArrow}${Math.abs(search.positionDelta)}) · ctr: ${search.ctrPercent}%`
			].join("\n")
		});

		if (search.topQueries.length > 0) {
			const lines = search.topQueries.map(
				(q, i) => `${i + 1}. ${q.query} (#${q.position.toFixed(1)}, ${q.clicks} clicks)`
			);
			fields.push({
				name: "top queries",
				value: lines.join("\n")
			});
		}
	} else {
		fields.push({
			name: "search performance",
			value: searchNote
		});
	}

	const probeLines = probes.map((p) => `${p.name}: ${p.ok ? "ok" : p.detail}`);
	fields.push({
		name: "endpoints",
		value: probeLines.join("\n")
	});

	return {
		username: "tangled seo monitor",
		avatar_url: "https://assets.tangled.network/tangled_og.png",
		embeds: [
			{
				title: "tangled weekly seo report",
				color,
				fields,
				footer: { text: "tangled seo" },
				timestamp: new Date().toISOString()
			}
		]
	};
}

export async function sendWeeklySeoReport(
	env: Env,
	options?: { dryRun?: boolean; mockGsc?: boolean; fetchImpl?: typeof fetch; now?: Date }
): Promise<{ ok: boolean; payload: DiscordWebhookPayload; status?: number; error?: string }> {
	const fetchImpl = options?.fetchImpl || fetch;
	const baseUrl = env.BASE_URL || "https://tangled.org";

	const probes = await probeEndpoints(baseUrl, fetchImpl);
	let search: GscReportData | null = null;
	let searchNote: string | undefined;
	if (options?.mockGsc) {
		search = getMockSearchMetrics();
	} else if (env.GSC_SERVICE_ACCOUNT) {
		const siteUrl = env.GSC_SITE_URL || `${baseUrl.replace(/\/+$/, "")}/`;
		try {
			search = await fetchSearchMetrics(env.GSC_SERVICE_ACCOUNT, siteUrl, fetchImpl, options?.now);
		} catch (err: any) {
			searchNote = `search console failed: ${err?.message || "unknown error"}`;
		}
	}
	const payload = buildDiscordEmbed(probes, search, searchNote);

	if (options?.dryRun || !env.DISCORD_WEBHOOK_URL || env.DISCORD_WEBHOOK_URL === "disabled") {
		return { ok: true, payload };
	}

	try {
		const res = await fetchImpl(env.DISCORD_WEBHOOK_URL, {
			method: "POST",
			headers: { "content-type": "application/json" },
			body: JSON.stringify(payload)
		});

		if (!res.ok) {
			const errText = await res.text();
			return { ok: false, payload, status: res.status, error: errText };
		}

		return { ok: true, payload, status: res.status };
	} catch (err: any) {
		return { ok: false, payload, error: err?.message || "webhook failed" };
	}
}
