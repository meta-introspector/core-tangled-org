import { error, json } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";
import { getConfig } from "#lib/server/config.ts";

// the landing's newsletter signup, relayed to the appview's /newsletter/signup (the form
// the old site posted to), which adds the address to the mailing list. the appview answers
// an htmx fragment with a 200 either way, so a rejected address is told apart by its text
export const POST: RequestHandler = async ({ request, fetch }) => {
	const body: unknown = await request.json().catch(() => null);
	const raw = (body as { email?: unknown } | null)?.email;
	const email = typeof raw === "string" ? raw.trim() : "";
	if (email.length > 320 || !/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(email)) {
		error(400, "Invalid email address.");
	}

	const res = await fetch(`${getConfig().apiUrl}/newsletter/signup`, {
		method: "POST",
		body: new URLSearchParams({ email, target: "home" })
	}).catch(() => null);
	if (!res?.ok) error(502, "Couldn't sign you up. Try again later.");
	if ((await res.text()).includes("Invalid email")) error(400, "Invalid email address.");

	return json({ ok: true });
};
