<script lang="ts">
	import GitHubImporter from "$lib/components/import/GitHubImporter.svelte";

	interface Props {}


	const account = {
		publicOrigin: "https://github.com",
		login: "ada",
		avatarUrl: "",
		email: "ada@example.test",
		keys: [],
		repos: [
			{
				id: 1,
				name: "alpha",
				fullName: "ada/alpha",
				description: "first",
				cloneUrl: "https://github.com/ada/alpha.git",
				htmlUrl: "https://github.com/ada/alpha",
				defaultBranch: "main"
			},
			{
				id: 2,
				name: "beta",
				fullName: "ada/beta",
				description: "second",
				cloneUrl: "https://github.com/ada/beta.git",
				htmlUrl: "https://github.com/ada/beta",
				defaultBranch: "main"
			},
			{
				id: 3,
				name: "gamma",
				fullName: "ada/gamma",
				description: "third",
				cloneUrl: "https://github.com/ada/gamma.git",
				htmlUrl: "https://github.com/ada/gamma",
				defaultBranch: "main"
			}
		]
	};

	const realFetch = globalThis.fetch;
	const earlierTask = {
		id: "task-earlier",
		ownerDid: "did:plc:alice",
		createdAt: "2026-09-16T00:00:00Z",
		jobs: [
			{
				id: "job-earlier",
				name: "delta",
				knotDid: "did:web:knot.example.test",
				sourceUrl: "https://github.com/ada/delta.git",
				private: false,
				status: "completed",
				attempts: 1
			}
		]
	};
	globalThis.fetch = (async (input, init) => {
		const href =
			typeof input === "string" ? input : input instanceof Request ? input.url : String(input);
		if (href.includes("migrator.example.test") && href.includes("listTasks")) {
			return Response.json({ tasks: [earlierTask] });
		}
		return realFetch(input as RequestInfo, init);
	}) as typeof fetch;

	const fetcher: typeof fetch = async (input) => {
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

<GitHubImporter
	knots={["knot.example.test"]}
	migratorUrl="https://migrator.example.test"
	{fetcher}
/>
