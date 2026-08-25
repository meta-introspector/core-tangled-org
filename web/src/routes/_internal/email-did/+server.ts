import { json } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";

// the verified email → did mapping lives in KV, populated once at cutover by
// cmd/email-did-migrate. plain git emails resolve to the signup did; the
// `__primary:` keys hold the reverse (did → primary email). best-effort: a
// missing binding (adapter-node, docker-compose), a missing key, or a kv
// error answers null and the frontend keeps the mailto link.
const MAX_LOOKUPS = 250;

export const GET: RequestHandler = async (event) => {
	const kv = event.platform?.env?.EMAIL_DID;
	if (!kv) return json({});

	// repeated params rather than a csv: query decoding happens before any
	// split could, and emails may legally contain commas
	const emails = event.url.searchParams.getAll("emails").filter(Boolean).slice(0, MAX_LOOKUPS);
	const dids = event.url.searchParams.getAll("primary_for").filter(Boolean).slice(0, MAX_LOOKUPS);

	if (emails.length === 0 && dids.length === 0) return json({});

	// lookups are case-insensitive, so read each distinct lowercased address
	// once even when the caller mixes cases; every original-case key keeps its
	// own response entry
	const distinctEmails = [...new Set(emails.map((email) => email.toLowerCase()))];
	const byLower = new Map(
		await Promise.all(
			distinctEmails.map(async (key) => [key, await kv.get(key).catch(() => null)] as const)
		)
	);

	const result: Record<string, string | null> = {};
	for (const email of emails) result[email] = byLower.get(email.toLowerCase()) ?? null;
	await Promise.all(
		dids.map(async (did) => {
			result[did] = await kv.get(`__primary:${did}`).catch(() => null);
		})
	);
	return json(result);
};
