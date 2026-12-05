export const codeFileContents = `import { serve } from "#lib/components/repo/server";
import { createRouter, type Router } from "#lib/components/repo/router";
import { logger } from "#lib/components/repo/logger";

interface ServerOptions {
	port: number;
	development: boolean;
}

const configureRoutes = (router: Router) => {
	router.get("/health", () => ({ status: "ok" }));
	router.get("/repos/:did", ({ did }) => loadRepo(did));
	router.get("/repos/:did/records", ({ did, query }) => listRecords(did, query));

	router.post("/repos/:did/index", async ({ did, body }) => {
		const result = await indexRepo(did, body.cursor);
		return { indexed: result.records, cursor: result.cursor };
	});
};

const options: ServerOptions = {
	port: Number(process.env.PORT ?? 5555),
	development: process.env.NODE_ENV !== "production"
};

const router = createRouter({ logger });
configureRoutes(router);

serve({
	...options,
	fetch: router.fetch,
	onError: (error) => logger.error({ error }, "request failed")
});
`;
