<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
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

	const offersNoPin = async ({ canvas }: PlayContext) => {
		await canvas.findByText("Description");
		await expect(canvas.queryByLabelText("Pin to profile")).toBeNull();
	};

	const offersAPin = async ({ canvas }: PlayContext) => {
		await expect(await canvas.findByLabelText("Pin to profile")).toBeVisible();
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
<Story name="Private repo" args={{ repo: { ...repo, private: true } }} play={offersNoPin} />
