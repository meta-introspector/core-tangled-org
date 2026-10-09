import { chromium } from "@playwright/test";

import { replay } from "./chores";
import { browserArgs } from "./config";

export default async () => {
	// a killed run leaves leaks, so the next run reports them and the end fails on them
	for (const what of await replay("dead")) console.warn("an earlier run's leftover:", what);
	const server =
		process.env.E2E_SHARED_BROWSER === "0"
			? undefined
			: await chromium.launchServer({ args: browserArgs });
	if (server) process.env.E2E_BROWSER_WS = server.wsEndpoint();
	return async () => {
		await server?.close();
		const failed = await replay("dead");
		if (failed.length) throw new Error(`could not tidy up:\n  ${failed.join("\n  ")}`);
	};
};
