<script lang="ts">
	import type { MigrationTask } from "#lib/api/migrator.ts";
	import type { GitHubRepo } from "#lib/github.ts";
	import GitHubImporter from "#lib/components/import/GitHubImporter.svelte";
	import type { Fetch } from "#lib/fetch.ts";

	interface Props {
		repos: GitHubRepo[];
		knots: string[];
		tasks: MigrationTask[];
		canBePrivate?: boolean;
	}

	let { repos, knots, tasks, canBePrivate }: Props = $props();

	const account = $derived({
		publicOrigin: "https://github.com",
		login: "ada",
		avatarUrl: "",
		email: "ada@example.test",
		keys: [],
		signingKeys: [],
		repos
	});

	const realFetch = globalThis.fetch;
	globalThis.fetch = (async (input, init) => {
		const href =
			typeof input === "string"
				? input
				: input instanceof Request
					? input.url
					: String(input);
		if (href.includes("migrator.example.test") && href.includes("listTasks")) {
			return Response.json({ tasks });
		}
		if (href.includes("migrator.example.test") && href.includes("getTask")) {
			const id = new URL(href).searchParams.get("taskId");
			const found = tasks.find((t) => t.id === id);
			if (found) return Response.json(found);
		}
		return realFetch(input as RequestInfo, init);
	}) as typeof fetch;

	const fetcher: Fetch = async (input) => {
		const href =
			typeof input === "string" ? input : input instanceof Request ? input.url : input.href;
		const pathname = new URL(href, location.origin).pathname;
		if (pathname === "/_internal/github") return Response.json(account);
		return new Response("fixture request not mocked", { status: 404 });
	};
	$effect(() => () => {
		globalThis.fetch = realFetch;
	});
</script>

<GitHubImporter {knots} {canBePrivate} migratorUrl="https://migrator.example.test" {fetcher} />
