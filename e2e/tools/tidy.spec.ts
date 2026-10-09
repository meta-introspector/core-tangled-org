import { expect, test } from "@playwright/test";
import { readdirSync } from "node:fs";

import { LEDGER, replay } from "../harness/chores";

// what a worker owed is replayed once it is gone, so this waits for its entries to clear
test("tidy what a stopped worker still owed", async () => {
	const worker = process.env.E2E_TIDY_FOR;
	test.setTimeout(90_000);
	await expect
		.poll(
			async () => {
				await replay("dead");
				return readdirSync(LEDGER).filter((name) => name.split("-")[1] === worker);
			},
			{ intervals: [1000], timeout: 80_000 }
		)
		.toEqual([]);
});
