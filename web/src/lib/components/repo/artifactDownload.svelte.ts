import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { createAction } from "#lib/action.svelte.ts";
import { openPrivateArtifact, type ArtifactSummary } from "#lib/api/artifact.ts";
import { knotFor } from "#lib/api/repo.ts";
import { didOf } from "#lib/api/syntax.ts";

interface ArtifactRepo {
	knot: string;
	private: boolean;
	repoDid?: string;
}

export const createArtifactDownload = (
	auth: { agent: OAuthUserAgent | null },
	repo: () => ArtifactRepo | undefined
) => {
	const open = createAction(
		async (agent: OAuthUserAgent, knot: string, repoDid: string, artifact: ArtifactSummary) => {
			await openPrivateArtifact(
				agent,
				{ knot: knotFor(knot), repoDid: didOf(repoDid) },
				artifact
			);
		}
	);

	return {
		get error() {
			return open.error;
		},
		click(event: Pick<Event, "preventDefault">, artifact: ArtifactSummary) {
			const home = repo();
			if (!auth.agent || !home?.private || !home.repoDid) return;
			event.preventDefault();
			void open.run(auth.agent, home.knot, home.repoDid, artifact);
		}
	};
};
