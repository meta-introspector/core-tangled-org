import { expect, test } from "@playwright/test";

import { knotRecords, tickets } from "../harness/api";
import { config } from "../harness/config";
import {
	bobbin,
	commentId,
	discussion,
	flow,
	hydrant,
	knot,
	not,
	page,
	pds,
	refusal,
	subscriptionId,
	testid,
	text,
	through,
	ticketId
} from "../harness/flow";
import { get, recordUrl, until } from "../harness/net";
import { isReady, startProcess, stopProcess } from "../harness/processes";
import { note } from "../harness/shared";

const KNOT = "knot2";

// a failed flow can leave the knot down, so the next test starts it again
test.afterEach(async () => {
	if (!(await isReady(KNOT))) await startProcess(KNOT);
});

flow("a comment sent while the knot is down is refused, lands nowhere, and works once it is back")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "the knot will go away" })
	.open(page.issue(ticketId))

	.step("the knot stops", () => stopProcess(KNOT))
	.fill(discussion, note)
	.click(testid("submit"))
	// caddy answers for the stopped knot, so it's a 502 to 504 and not a dropped connection
	.refused(commentId, [502, 503, 504])
	.sees(refusal)
	.step("the box still holds the text", async (ctx) =>
		expect(discussion.locate(ctx.page, ctx)).toHaveValue(note)
	)

	.step("the knot comes back", () => startProcess(KNOT))
	.step("the knot has no comment", async (ctx) => {
		const listed = await until("the knot should answer again", 30_000, async () => {
			const records = await knotRecords(ctx.repo.did, commentId.nsid).catch(() => undefined);
			return [records !== undefined, "it isn't answering yet", records];
		});
		expect(listed).toHaveLength(0);
	})
	// hydrant only redials after its backoff, and backfills what it missed once it does
	.step("hydrant listens to the knot again", async (ctx) => {
		const probe = await tickets.open(ctx.actor, ctx.repo.did, "is hydrant back");
		await until("hydrant should have the probe", 60_000, async () => {
			const { status } = await get(recordUrl(config.hydrantUrl, probe.uri));
			return [status === 200, `it answered ${status}`];
		});
	})
	.click(testid("submit"))
	.trace(commentId, through(knot, hydrant, bobbin))
	.trace(subscriptionId, through(pds))
	.sees(text(note))
	.sees(not(refusal));
