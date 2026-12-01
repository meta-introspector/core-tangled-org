import { render } from "svelte/server";
import { expect, it } from "vitest";
import { githubImportDatasets } from "#fixtures/githubImportWorstCase.ts";
import RepoRow from "#lib/components/import/RepoRow.svelte";

it.each([false, true])(
	"shows a draft's private badge only with the preview (%s)",
	async (canBePrivate) => {
		const [repo] = githubImportDatasets.demo.repos;
		const { body } = await render(RepoRow, {
			props: {
				repo,
				canBePrivate,
				name: repo.name,
				description: "",
				knot: "knot.test",
				visibility: "private",
				knots: [],
				editing: false,
				onEdit: () => {},
				onSave: () => {}
			}
		});
		expect(body.includes("Private on Tangled")).toBe(canBePrivate);
	}
);
