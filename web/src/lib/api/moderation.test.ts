import { expect, it, vi } from "vitest";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createReport } from "#lib/api/moderation.ts";
import type { Fetch } from "#lib/fetch.ts";

it.each([true, undefined])(
	"does not send a report for a record with private=%s",
	async (visibility) => {
		const handle = vi.fn<Fetch>(async () => Response.json({ id: 1 }));
		const agent = { handle } as unknown as OAuthUserAgent;
		const subject = {
			kind: "record" as const,
			uri: "at://did:plc:hiddenrepo/org.tangled.track.ticket/hidden-ticket",
			cid: "bafyreigp5x4xzzqafp3kcrv3s23igsghnuf6rpy7s5azk4wxhp4avjlz4a",
			private: visibility
		};
		const result = await createReport(agent, "did:web:labeler.test", {
			subject,
			reasonType: "com.atproto.moderation.defs#reasonOther"
		}).catch((cause: unknown) => cause);
		expect(handle.mock.calls.map(([input, init]) => [String(input), init?.body])).toEqual([]);
		expect(result).toBeInstanceOf(Error);
	}
);
