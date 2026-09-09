import { sendWeeklySeoReport, type Env } from "./report";

export default {
	async scheduled(_event: ScheduledEvent, env: Env, ctx: ExecutionContext): Promise<void> {
		ctx.waitUntil(sendWeeklySeoReport(env));
	},

	async fetch(): Promise<Response> {
		return new Response("not found", { status: 404 });
	}
};
