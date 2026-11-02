<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import CloneDropdown from "#lib/components/repo/CloneDropdown.svelte";
	import { repo } from "#fixtures/repo.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const selfHostedRepo = { ...repo, knot: "https://git.example.test:8443" };
	const repoWithoutDid = { ...repo, repoDid: undefined };

	const openMenu = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		await userEvent.click(canvas.getByRole("button", { name: "Clone this repository" }));
		await waitFor(() => expect(canvas.getByRole("menu")).toBeVisible());
	};

	const selectPermalink = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		await openMenu({ canvas, userEvent });
		await userEvent.click(canvas.getByRole("checkbox", { name: "Use permalink" }));
		await expect(canvas.getByText("git@tangled.org:did:plc:repo")).toBeVisible();
	};

	const selfHostedSsh = async (context: PlayContext<"canvas" | "userEvent">) => {
		await openMenu(context);
		await expect(
			context.canvas.getByText("git@git.example.test:alice.test/tangled")
		).toBeVisible();
	};

	const noPermalink = async (context: PlayContext<"canvas" | "userEvent">) => {
		await openMenu(context);
		await expect(context.canvas.queryByRole("checkbox", { name: "Use permalink" })).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Repo/CloneDropdown",
		component: CloneDropdown,
		tags: ["autodocs"],
		args: {
			repo,
			ref: "main",
			bobbinUrl: "https://bobbin.example.test"
		}
	});
</script>

<Story name="Opened clone menu" play={openMenu} />
<Story name="Permalink URLs" play={selectPermalink} />
<Story
	name="Self-hosted knot normalizes SSH host"
	args={{ repo: selfHostedRepo, ref: "feature/demo" }}
	play={selfHostedSsh}
/>
<Story name="Repository without DID" args={{ repo: repoWithoutDid }} play={noPermalink} />
