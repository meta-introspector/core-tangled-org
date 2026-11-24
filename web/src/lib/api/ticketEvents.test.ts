import { expect, it, vi } from "vitest";
import { createBobbinClient } from "#lib/api/client.ts";
import { TICKET_AUTHOR_DOCS } from "#lib/api/descriptors.ts";
import { TYPE_MINIDOC } from "#lib/api/enrich.ts";
import { labelDefinitionUri, type SubjectLabels } from "#lib/api/labels.ts";
import { loadTicketEvents } from "#lib/api/ticketEvents.ts";
import type { Fetch } from "#lib/fetch.ts";

const NSID = "org.tangled.temp.track.listTicketEvents";
const REPO = "did:plc:repo";
const at = "2026-01-02T00:00:00.000Z";

it("turns ticket diffs into timeline events with handles and label names", async () => {
	const doc = (did: string, handle: string) => ({
		[TICKET_AUTHOR_DOCS.source]: { [TYPE_MINIDOC]: { did, handle } }
	});
	const fetchMock = vi.fn<Fetch>().mockResolvedValue(
		Response.json({
			output: {
				events: [
					{
						$type: `${NSID}#eventStateChanged`,
						actor: "did:plc:amy",
						createdAt: at,
						state: "open"
					},
					{
						$type: `${NSID}#eventAssigned`,
						actor: "did:plc:amy",
						createdAt: at,
						added: ["did:plc:bob"],
						removed: ["did:plc:amy"]
					},
					{
						$type: `${NSID}#eventLabeled`,
						actor: "did:plc:amy",
						createdAt: at,
						added: [{ key: "bug" }],
						removed: [{ key: "deleted" }]
					},
					// every label in it is gone, so nothing is left to show
					{
						$type: `${NSID}#eventLabeled`,
						actor: "did:plc:amy",
						createdAt: at,
						removed: [{ key: "deleted" }]
					},
					{
						$type: `${NSID}#eventTitleChanged`,
						actor: "did:plc:amy",
						createdAt: at,
						from: { text: "a" },
						to: { text: "b" }
					}
				]
			},
			data: {
				"did:plc:amy": doc("did:plc:amy", "amy.test"),
				"did:plc:bob": doc("did:plc:bob", "bob.test")
			}
		})
	);
	const ctx = createBobbinClient({ serviceUrl: "https://bobbin.test", fetch: fetchMock });
	const labels: SubjectLabels = {
		definitions: [
			{
				uri: labelDefinitionUri(REPO, "bug"),
				value: { $type: "org.tangled.label.definition", name: "bug", createdAt: at }
			}
		],
		applied: {}
	};

	const events = await loadTicketEvents(
		ctx,
		`at://${REPO}/org.tangled.track.ticket/3abc`,
		REPO,
		Promise.resolve(labels)
	);

	const amy = { did: "did:plc:amy", handle: "amy.test" };
	expect(events).toEqual([
		{ kind: "reopened", id: "0-0", actor: amy, createdAt: at },
		{
			kind: "assigned",
			assignee: { did: "did:plc:bob", handle: "bob.test" },
			id: "1-0",
			actor: amy,
			createdAt: at
		},
		{ kind: "unassigned", assignee: amy, id: "1-1", actor: amy, createdAt: at },
		{ kind: "labeled", added: ["bug"], removed: [], id: "2-0", actor: amy, createdAt: at },
		{ kind: "renamed", from: "a", to: "b", id: "4-0", actor: amy, createdAt: at }
	]);
	expect(JSON.parse(String(fetchMock.mock.calls[0][1]?.body))).toMatchObject({
		xrpc: NSID,
		params: { limit: 1000 }
	});
});
