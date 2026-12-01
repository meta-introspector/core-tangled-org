<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, screen, userEvent, waitFor, within } from "storybook/test";
	import { installFetch } from "#storybook/installFetch.ts";
	import { repo } from "#fixtures/repo.ts";
	import type { RecordView, RepoRecord } from "#lib/api/records.ts";
	import RepoGeneralForm from "#lib/components/settings/RepoGeneralForm.svelte";
	import type { PlayContext } from "#storybook/play.ts";

	const record: RecordView<RepoRecord> = {
		uri: repo.uri,
		cid: "bafyrepo",
		value: {
			$type: "org.tangled.repo.manifest",
			declaration: { owner: repo.ownerDid, name: repo.name },
			createdAt: "2026-08-01T00:00:00Z"
		}
	} as RecordView<RepoRecord>;

	const offersPublication = async ({ canvas }: PlayContext) => {
		await expect(canvas.queryByLabelText("Pin to profile")).toBeNull();
		await userEvent.click(await canvas.findByRole("button", { name: "Make public" }));
		const dialog = await screen.findByRole("dialog", { name: "Make this repository public?" });
		await waitFor(async () => {
			const warning = within(dialog).getByText(/full history/);
			await expect(warning).toBeVisible();
			await expect(warning).toHaveTextContent(/deleted issues and comments/);
			await expect(warning).toHaveTextContent(/earlier versions/);
			await expect(within(dialog).getByText("This cannot be undone.")).toBeVisible();
		});
		await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
		await waitFor(() => expect(dialog).not.toBeVisible());
	};

	const offersAPin = async ({ canvas }: PlayContext) => {
		await expect(await canvas.findByLabelText("Pin to profile")).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Make public" })).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Settings/RepoGeneralForm",
		component: RepoGeneralForm,
		parameters: { auth: true },
		args: {
			repo,
			record,
			branches: ["main"],
			labels: [],
			owner: true,
			bobbinUrl: "https://bobbin.test"
		},
		beforeEach: () => installFetch(() => Response.json({ error: "NotFound" }, { status: 404 }))
	});
</script>

<Story name="Public repo" play={offersAPin} />
<Story
	name="Private repo"
	args={{ repo: { ...repo, private: true }, privateReposPreview: true }}
	play={offersPublication}
/>
<Story
	name="Private repo collaborator"
	args={{ repo: { ...repo, private: true }, privateReposPreview: true, owner: false }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("General")).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Make public" })).toBeNull();
	}}
/>

<Story
	name="Private organization repo"
	args={{ repo: { ...repo, private: true }, privateReposPreview: true, actAs: repo.ownerDid }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("General")).toBeVisible();
		await expect(canvas.queryByRole("button", { name: "Make public" })).toBeNull();
	}}
/>

<Story
	name="Private repo owner without the preview"
	args={{ repo: { ...repo, private: true } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByText("General")).toBeVisible();
		const publish = await canvas
			.findByRole("button", { name: "Make public" })
			.catch(() => null);
		await expect(publish).toBeNull();
		await expect(canvas.queryByText("This repository is private.")).toBeNull();
	}}
/>
