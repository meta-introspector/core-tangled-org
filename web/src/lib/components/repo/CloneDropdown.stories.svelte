<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import CloneDropdown from "#lib/components/repo/CloneDropdown.svelte";
	import { repo } from "#fixtures/repo.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const selfHostedRepo: typeof repo = {
		...repo,
		knot: "https://git.example.test:8443",
		ownerHandle: "olaren.test"
	};
	const repoWithoutDid: typeof repo = {
		...repo,
		repoDid: undefined,
		ownerHandle: "olaren.test"
	};
	const signedIn = { accounts: [{ did: "did:plc:nel", handle: "nel.pet" }] };
	const openMenu = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		await userEvent.click(canvas.getByRole("button", { name: "Clone this repository" }));
		await waitFor(() => expect(canvas.getByRole("menu")).toBeVisible());
	};

	const selectPermalink = async ({ canvas, userEvent }: PlayContext<"canvas" | "userEvent">) => {
		await openMenu({ canvas, userEvent });
		await userEvent.click(canvas.getByRole("checkbox", { name: "Use permalink" }));
		await expect(canvas.getByText("nel.pet@tangled.org:did:plc:repo")).toBeVisible();
	};

	const selfHostedSsh = async (context: PlayContext<"canvas" | "userEvent">) => {
		await openMenu(context);
		await expect(
			context.canvas.getByText("nel.pet@git.example.test:olaren.test/tangled")
		).toBeVisible();
	};

	const noPermalink = async (context: PlayContext<"canvas" | "userEvent">) => {
		await openMenu(context);
		await expect(context.canvas.queryByRole("checkbox", { name: "Use permalink" })).toBeNull();
		await expect(context.canvas.getByText("git@tangled.org:olaren.test/tangled")).toBeVisible();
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

<Story name="Opened clone menu" parameters={{ auth: false }} play={openMenu} />
<Story name="Permalink URLs" parameters={{ auth: signedIn }} play={selectPermalink} />
<Story
	name="Normalizes self-hosted knot's SSH host"
	args={{ repo: selfHostedRepo, ref: "feature/demo" }}
	parameters={{ auth: signedIn }}
	play={selfHostedSsh}
/>
<Story
	name="Git repo without DID"
	parameters={{ auth: false }}
	args={{ repo: repoWithoutDid }}
	play={noPermalink}
/>
