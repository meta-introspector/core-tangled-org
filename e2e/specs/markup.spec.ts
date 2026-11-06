import { config } from "../harness/config";
import {
	bobbin,
	commentId,
	flow,
	hydrant,
	knot,
	page,
	pds,
	record,
	subscriptionId,
	target,
	testid,
	through,
	ticketId,
	within
} from "../harness/flow";
import { get, until } from "../harness/net";

const writing = within(testid("commentEditor", { mode: "new" }), testid("body"));
const sending = within(testid("commentEditor", { mode: "new" }), testid("submit"));

const inComment = (describe: string, css: string) =>
	target(describe, (tab) => tab.locator(`[data-testid="commentBody"] ${css}`).first());
const drawn = inComment("the diagram", "[data-mermaid] svg");
const coloured = inComment("a highlighted token", 'pre span[style*="--diffs"]');

const markdown = [
	"a diagram and some code",
	"",
	"```mermaid",
	"flowchart LR",
	"  A --> B",
	"```",
	"",
	"```ts",
	"const answer: number = 42;",
	"```"
].join("\n");

flow("a comment's code and diagram are drawn by the server and stay after a reload")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "show me the markup" })
	.open(page.issue(ticketId))
	.fill(writing, markdown)
	.click(sending)
	.trace(commentId, through(knot, hydrant, bobbin))
	.trace(subscriptionId, through(pds))
	.sees(drawn)
	.sees(coloured)
	.step("the page's own html already holds both, no script needed", async (ctx) => {
		const path = page.issue(ticketId).path(ctx);
		await until(
			`the html of ${path} should hold the diagram and the code`,
			30_000,
			async () => {
				const { status, body } = await get(`${config.webUrl}${path}`);
				const html = String(body);
				const diagram = html.includes("data-mermaid") && html.includes("<svg");
				const code = html.includes("--diffs-token");
				return [
					status === 200 && diagram && code,
					`${status}, diagram ${diagram}, code ${code}`,
					html
				];
			}
		);
	})
	.reload()
	.sees(drawn)
	.sees(coloured);

const first = record("org.tangled.feed.reaction");
const second = record("org.tangled.feed.reaction");
const third = record("org.tangled.feed.reaction");

const pick = (kind: string) => testid("handlePick", { kind });
const chip = (kind: string, count: number) => testid("reactionChip", { kind, count });

flow("different emojis on one issue are counted apart across two people")
	.actor("owner")
	.repo()
	.ticket(ticketId, { title: "react a lot" })
	.open(page.issue(ticketId))
	.click(target("the issue's picker", (tab) => tab.locator('[data-testid="react"]').first()))
	.click(pick("🎉"))
	.trace(first, through(knot, hydrant, bobbin))
	.sees(chip("🎉", 1))
	.click(target("the issue's picker", (tab) => tab.locator('[data-testid="react"]').first()))
	.click(pick("🚀"))
	.trace(second, through(knot, hydrant, bobbin))
	.sees(chip("🎉", 1))
	.sees(chip("🚀", 1))

	.actor("fan")
	.open(page.issue(ticketId))
	.sees(chip("🎉", 1))
	.sees(chip("🚀", 1))
	.click(testid("reactionChip", { kind: "🎉" }))
	.trace(third, through(knot, hydrant, bobbin))
	.sees(chip("🎉", 2))
	.sees(chip("🚀", 1))
	.reload()
	.sees(chip("🎉", 2))
	.sees(chip("🚀", 1));
