import { json } from "@sveltejs/kit";
import type { RequestHandler } from "./$types";
import { noStore } from "#lib/server/github/http.ts";
import { forwardMigratorTask, privateSourceToken } from "#lib/server/github/migratorTask.ts";

export const POST: RequestHandler = async (event) => {
	const authorization = event.request.headers.get("authorization");
	if (!authorization) return json({ error: "Unauthorized" }, { status: 401, headers: noStore() });

	const input = (await event.request.json().catch(() => null)) as {
		taskId?: unknown;
		jobId?: unknown;
	} | null;
	if (typeof input?.taskId !== "string" || typeof input.jobId !== "string")
		return json(
			{ error: "InvalidRequest", message: "expected task and job ids" },
			{ status: 400, headers: noStore() }
		);

	const githubToken = await privateSourceToken(event, authorization);
	if (!githubToken)
		return json(
			{
				error: "GitHubRequired",
				message: "Connect the GitHub account that owns the source to retry this migration."
			},
			{ status: 403, headers: noStore() }
		);

	return forwardMigratorTask(event, "retryJob", authorization, {
		taskId: input.taskId,
		jobId: input.jobId,
		githubToken
	});
};
