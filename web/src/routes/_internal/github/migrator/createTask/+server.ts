import { json } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";
import { noStore } from "#lib/server/github/http.ts";
import { forwardMigratorTask, privateSourceToken } from "#lib/server/github/migratorTask.ts";

const object = (value: unknown): Record<string, unknown> | null =>
	value !== null && typeof value === "object" && !Array.isArray(value)
		? (value as Record<string, unknown>)
		: null;

export const POST: RequestHandler = async (event) => {
	const { request } = event;
	const authorization = request.headers.get("authorization");
	if (!authorization) return json({ error: "Unauthorized" }, { status: 401, headers: noStore() });

	const input = await request
		.json()
		.then(object)
		.catch(() => null);
	if (!input)
		return json(
			{ error: "InvalidRequest", message: "expected a JSON object" },
			{ status: 400, headers: noStore() }
		);

	const hasPrivate =
		Array.isArray(input.jobs) && input.jobs.some((job) => object(job)?.private === true);
	const githubToken = hasPrivate ? await privateSourceToken(event, authorization) : null;
	return forwardMigratorTask(event, "createTask", authorization, {
		requestId: input.requestId,
		jobs: input.jobs,
		...(githubToken ? { githubToken } : {})
	});
};
