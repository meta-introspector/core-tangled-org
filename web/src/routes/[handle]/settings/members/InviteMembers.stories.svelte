<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import InviteMembers from "#routes/[handle]/settings/members/InviteMembers.svelte";
	import { installFetch } from "#storybook/installFetch.ts";

	const actors = [
		{ did: "did:plc:bob", handle: "bob.tngl.sh" },
		{ did: "did:plc:charlie", handle: "charlie.tngl.sh" },
		{ did: "did:plc:natalie", handle: "natalie.tld" }
	];

	const repos = [
		{ did: "did:plc:repo-core", name: "core", description: "The Tangled CLI" },
		{ did: "did:plc:repo-docs", name: "docs", description: "Documentation" }
	];

	const respond = (url: URL) => {
		if (url.pathname === "/xrpc/org.tangled.actor.searchActorsTypeahead") {
			const q = (url.searchParams.get("q") ?? "").toLowerCase();
			return Response.json({
				actors: actors
					.filter((actor) => actor.handle.includes(q))
					.map((actor) => ({
						...actor,
						uri: `at://${actor.did}/org.tangled.actor.profile/self`
					}))
			});
		}
		const manifestOf = (repo: (typeof repos)[number]) => ({
			uri: `at://${repo.did}/org.tangled.repo.manifest/self`,
			cid: "bafyreidhfhdksbszyhzjpgmwibatbcwcibdqmdskyyvwwin2x3",
			value: {
				$type: "org.tangled.repo.manifest",
				declaration: { name: repo.name, owner: "did:plc:organization-tangled" },
				description: repo.description,
				createdAt: "2026-01-05T09:00:00.000Z"
			}
		});
		if (url.pathname === "/xrpc/org.tangled.query.enrichResponse")
			return Response.json({
				output: { items: repos.map(manifestOf), cursor: null },
				data: {}
			});
		const repo = repos.find((candidate) => url.searchParams.get("repoDid") === candidate.did);
		if (url.pathname === "/xrpc/org.tangled.repo.getRepoByRepoDid" && repo)
			return Response.json({ ...manifestOf(repo), knot: "knot.tngl.sh" });
		return undefined;
	};

	const { Story } = defineMeta({
		title: "Settings/InviteMembers",
		component: InviteMembers,
		args: { handle: "tangled.org", did: "did:plc:organization-tangled" },
		parameters: { auth: true },
		beforeEach: () => installFetch(respond)
	});
</script>

<Story
	name="Handle typeahead"
	play={async ({ canvas, userEvent }) => {
		const input = canvas.getByRole("textbox", { name: "Handles" });
		await expect(canvas.queryByRole("option")).not.toBeInTheDocument();
		await expect(canvas.getByRole("link", { name: "Members" })).toHaveAttribute(
			"href",
			"/tangled.org?tab=settings&section=members"
		);

		await userEvent.type(input, "bob");
		const option = await canvas.findByRole("option", { name: /bob\.tngl\.sh/ });
		await expect(
			canvas.queryByRole("option", { name: /natalie\.tld/ })
		).not.toBeInTheDocument();
		await userEvent.click(option);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Remove bob.tngl.sh" })).toBeVisible()
		);
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Invite 1 member" })).toBeEnabled()
		);

		await userEvent.type(input, "charlie.tngl.sh{Enter}");
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Remove charlie.tngl.sh" })).toBeVisible()
		);
		await expect(canvas.getByRole("button", { name: "Invite 2 members" })).toBeEnabled();

		await userEvent.type(input, "not a handle{Enter}");
		await waitFor(() => expect(canvas.getByText("Not a valid handle")).toBeVisible());
		await expect(canvas.getByRole("button", { name: "Invite 2 members" })).toBeEnabled();

		await userEvent.clear(input);
		await userEvent.type(input, "alice.tngl.sh{Enter}");
		await waitFor(() => expect(canvas.getByText("You're already a member")).toBeVisible());
		await expect(canvas.getByRole("button", { name: "Invite 2 members" })).toBeEnabled();
		await userEvent.clear(input);

		await userEvent.click(canvas.getByRole("button", { name: "Remove bob.tngl.sh" }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: "Invite 1 member" })).toBeEnabled()
		);
	}}
/>
