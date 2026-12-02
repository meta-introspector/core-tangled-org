import { mount, unmount } from "svelte";
import { afterEach, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { githubImportDatasets } from "#fixtures/githubImportWorstCase.ts";
import RepoRow from "#lib/components/import/RepoRow.svelte";

let component: ReturnType<typeof mount> | undefined;
afterEach(async () => {
	if (component) await unmount(component);
	component = undefined;
});

const [repo] = githubImportDatasets.demo.repos;

it("moves a row made private onto a knot that can host it", async () => {
	const onSave = vi.fn();
	component = mount(RepoRow, {
		target: document.body,
		props: {
			repo: { ...repo, private: false },
			canBePrivate: true,
			name: repo.name,
			description: "",
			knot: "old.test",
			visibility: "public",
			knots: ["old.test", "able.test"],
			privateKnots: ["able.test"],
			editing: true,
			onEdit: () => {},
			onSave
		}
	});
	await page.getByRole("switch", { name: "Private on Tangled" }).click();
	await page.getByRole("button", { name: `Save ${repo.fullName}` }).click();
	expect(onSave).toHaveBeenCalledWith(
		expect.objectContaining({ visibility: "private", knot: "able.test" })
	);
});
