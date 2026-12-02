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
	const privateRepo: typeof repo = {
		...repo,
		knot: "did:web:git.example.test%3A8443",
		private: true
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
		await expect(
			canvas.getByText(`${location.origin}/${repo.ownerHandle}/${repo.name}`)
		).toBeVisible();
		await userEvent.click(canvas.getByRole("checkbox", { name: "Use permalink" }));
		await expect(canvas.getByText(`${location.origin}/${repo.repoDid}`)).toBeVisible();
		await expect(canvas.getByText("nel.pet@tangled.org:did:plc:repo")).toBeVisible();
		await expect(canvas.getByRole("link", { name: ".zip" })).toHaveAttribute(
			"href",
			"https://bobbin.example.test/xrpc/org.tangled.temp.git.getArchive?repo=did%3Aplc%3Arepo&ref=main&format=zip&prefix=tangled-main"
		);
	};

	const selfHostedSsh = async (context: PlayContext<"canvas" | "userEvent">) => {
		await openMenu(context);
		await expect(
			context.canvas.getByText("nel.pet@git.example.test:olaren.test/tangled")
		).toBeVisible();
	};

	const privateClone = async (context: PlayContext<"canvas" | "userEvent">) => {
		const { canvas, userEvent } = context;
		await openMenu(context);
		const https = canvas
			.getAllByTestId("cloneUrlValue")
			.find((url) => url.dataset.label === "HTTPS");
		await expect(https).toHaveTextContent(
			`https://git.example.test:8443/${privateRepo.ownerDid}/${privateRepo.name}`
		);
		await userEvent.click(canvas.getByRole("checkbox", { name: "Use permalink" }));
		await expect(https).toHaveTextContent(
			`https://git.example.test:8443/${privateRepo.repoDid}`
		);
		await expect(canvas.queryByTestId("downloadArchiveLink")).toBeNull();
		await expect(canvas.getByRole("button", { name: ".tar.gz", exact: true })).toBeEnabled();
		await expect(canvas.getByRole("button", { name: ".zip" })).toBeEnabled();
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
	name="Private clone URLs stay on the knot"
	parameters={{ auth: signedIn }}
	args={{ repo: privateRepo }}
	play={privateClone}
/>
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
