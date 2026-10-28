import { json } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";
import { getConfig } from "#lib/server/config.ts";

// the email-did worker holds the mapping; this keeps its token server-side. best-effort:
// unconfigured or failing, it answers {} and the frontend keeps the mailto link
export const GET: RequestHandler = async ({ url, fetch }) => {
	const { emailDidUrl, emailDidToken } = getConfig();
	const emails = url.searchParams.getAll("emails").filter(Boolean);
	if (!emailDidUrl || !emailDidToken || emails.length === 0) return json({});

	const query = new URLSearchParams(emails.map((email) => ["emails", email]));
	try {
		const res = await fetch(`${emailDidUrl}/?${query}`, {
			headers: { authorization: `Bearer ${emailDidToken}` }
		});
		return json(res.ok ? await res.json() : {});
	} catch {
		return json({});
	}
};
