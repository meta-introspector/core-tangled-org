import { defineConfig } from "@playwright/test";

import { browserArgs, config } from "./harness/config";

export default defineConfig({
	globalSetup: "./harness/global.ts",
	fullyParallel: true,
	workers: 12,
	timeout: 90_000,
	expect: { timeout: 2_000 },
	reporter: [["./harness/reporter.ts", { html: process.env.E2E_REPORT }]],
	use: {
		baseURL: config.webUrl,
		ignoreHTTPSErrors: true,
		// screenshots are most of a trace's cost, the dom snapshots show each step
		trace: { mode: "retain-on-failure", screenshots: false },
		launchOptions: { args: browserArgs }
	},
	projects: [
		{ name: "setup", testMatch: "harness/auth.setup.ts" },
		{ name: "flows", testDir: "specs", dependencies: ["setup"] },
		...(process.env.E2E_SWEEP ? [{ name: "sweep", testDir: "tools" }] : [])
	]
});
