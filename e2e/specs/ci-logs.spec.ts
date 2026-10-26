import { expect } from "@playwright/test";

import { config } from "../harness/config";
import { flow } from "../harness/flow";
import { workflow, workflowPath } from "../harness/shared";
import type { Ctx } from "../harness/vocabulary";

// localinfra/pc sets this as the spindle's logs address
const LOGS = { host: "spindle.tngl.boltless.dev", port: 3333 };
// knot2's did document has no spindle service. the knot can't notify it
const NOT_A_SPINDLE = "did:web:knot2.tngl.boltless.dev";

const command = (ctx: Ctx) =>
	`remote:    ssh -t -p ${LOGS.port} ${LOGS.host} ${ctx.repo.did} ${ctx.pushed.sha}`;

const noHint = async (ctx: Ctx) => {
	expect(ctx.pushed.output).not.toContain("ssh -t");
};

flow("a push that schedules a pipeline prints the spindle's ci logs command")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ [workflowPath]: workflow })
	.step("the push output has the spindle's ssh command", async (ctx) => {
		expect(ctx.pushed.output).toContain("remote: -> Browse CI logs in your terminal:");
		expect(ctx.pushed.output).toContain(command(ctx));
	});

flow("a repo without a spindle gets no ci logs command")
	.actor("owner")
	.repo()
	.push({ [workflowPath]: workflow })
	.step("the push output has no ssh command", noHint);

flow("a push that skips ci gets no ci logs command")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ [workflowPath]: workflow }, { options: ["skip-ci"] })
	.step("the push output has no ssh command", noHint);

flow("a push without workflows gets no ci logs command")
	.actor("owner")
	.repo({ spindle: config.spindleDid })
	.push({ "e2e/readme.txt": "no ci here\n" })
	.step("the push output has no ssh command", noHint);

flow("a spindle the knot can't notify gets no ci logs command")
	.actor("owner")
	.repo({ spindle: NOT_A_SPINDLE })
	.push({ [workflowPath]: workflow })
	.step("the push output has no ssh command", noHint);
