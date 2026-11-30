<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import GitHubImporterFixture from "#lib/components/import/GitHubImporterFixture.svelte";
	import DatasetToggle from "#storybook/DatasetToggle.svelte";
	import { serviceAuth } from "#storybook/respond.ts";
	import {
		githubImportDatasets,
		type GitHubImportDatasetName
	} from "#fixtures/githubImportWorstCase.ts";

	const { Story } = defineMeta({
		title: "Import/GitHubImporter",
		component: GitHubImporterFixture,
		tags: ["autodocs"],
		args: githubImportDatasets.demo
	});
	const [alpha, beta] = githubImportDatasets.demo.repos;
	const respond = (pathname: string) => {
		if (pathname.includes("getServiceAuth")) return serviceAuth(pathname);
		if (pathname.includes("listTasks"))
			return Response.json({ tasks: githubImportDatasets.demo.tasks });
		return Promise.reject(new Error("fixture write rejected"));
	};

	const datasetOptions: { value: GitHubImportDatasetName; label: string }[] = [
		{ value: "demo", label: "Demo data" },
		{ value: "worst", label: "Worst case" },
		{ value: "empty", label: "Empty" },
		{ value: "one", label: "One" },
		{ value: "huge", label: "1,284 repos" }
	];
</script>

<Story
	name="Bulk failures surface the reason"
	parameters={{ auth: { respond } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() =>
			expect(canvas.getByRole("checkbox", { name: `Select ${alpha.fullName}` })).toBeEnabled()
		);
		await expect(canvas.getByTitle(alpha.fullName)).toHaveTextContent("alpha");
		await userEvent.click(canvas.getByRole("checkbox", { name: `Select ${alpha.fullName}` }));
		await userEvent.click(canvas.getByRole("checkbox", { name: `Select ${beta.fullName}` }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /migrate 2 repositories/i })).toBeEnabled()
		);
		await userEvent.click(canvas.getByRole("button", { name: /migrate 2 repositories/i }));
		await waitFor(() => expect(canvas.getAllByText("Failed")).toHaveLength(2));
	}}
/>

<Story
	name="Knot edit survives saving and selecting the repo"
	args={{ ...githubImportDatasets.demo, knots: ["knot.example.test", "k.example.test"] }}
	parameters={{ auth: { respond } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const checkbox = () => canvas.getByRole("checkbox", { name: `Select ${alpha.fullName}` });
		await waitFor(() => expect(checkbox()).toBeEnabled());
		await userEvent.click(canvas.getByRole("button", { name: `Edit ${alpha.fullName}` }));
		const [knotSelect] = canvas
			.getAllByRole("combobox", { name: "Destination knot" })
			.filter((element) => element.checkVisibility());
		await userEvent.selectOptions(knotSelect, "k.example.test");
		await userEvent.click(canvas.getByRole("button", { name: `Save ${alpha.fullName}` }));
		await userEvent.click(checkbox());
		await expect(checkbox()).toBeChecked();
		await waitFor(() => expect(canvas.getByTitle("k.example.test")).toBeInTheDocument());
	}}
/>

<Story
	name="Private sources stay private"
	args={{ repos: [{ ...alpha, private: true }], canBePrivate: true }}
	parameters={{ auth: { respond } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const checkbox = () => canvas.getByRole("checkbox", { name: `Select ${alpha.fullName}` });
		await waitFor(() => expect(checkbox()).toBeEnabled());
		await userEvent.click(checkbox());
		await userEvent.click(canvas.getByRole("button", { name: `Edit ${alpha.fullName}` }));
		const visibility = canvas.getByRole("switch", { name: "Private on Tangled" });
		await expect(visibility).toBeChecked();
		await expect(visibility).toBeDisabled();
		await userEvent.click(visibility);
		await userEvent.click(canvas.getByRole("button", { name: `Save ${alpha.fullName}` }));
		await expect(canvas.getByText("Private on Tangled")).toBeInTheDocument();
	}}
/>

<Story
	name="A saved public choice cannot override a private source"
	args={{ repos: [{ ...alpha, private: true }], canBePrivate: true }}
	parameters={{ auth: { respond } }}
	beforeEach={() => {
		const key = "tangled.import.github";
		sessionStorage.setItem(
			key,
			JSON.stringify([
				{
					id: alpha.id,
					name: "restored-alpha",
					description: "",
					knot: githubImportDatasets.demo.knots[0],
					visibility: "public"
				}
			])
		);
		return () => sessionStorage.removeItem(key);
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(await canvas.findByText("restored-alpha")).toBeVisible();
		await expect(canvas.getByText("Private on Tangled")).toBeInTheDocument();
	}}
/>

<Story
	name="Break UI"
	globals={{ a11y: { manual: true } }}
	args={{ dataset: "worst" } as never}
	argTypes={{
		dataset: { control: "inline-radio", options: datasetOptions.map(({ value }) => value) }
	} as never}
	parameters={{
		auth: { respond },
		sveltekit_experimental: {
			state: { page: { url: new URL("http://localhost/iframe.html?migrator=granted") } }
		}
	}}
>
	{#snippet template(args, context)}
		{@const name = ((args as { dataset?: GitHubImportDatasetName }).dataset ??
			"worst") as GitHubImportDatasetName}
		{@const set = githubImportDatasets[name]}
		{#key name}
			<GitHubImporterFixture
				repos={set.repos}
				knots={set.knots}
				tasks={set.tasks}
				canBePrivate
			/>
		{/key}
		<DatasetToggle storyId={context.id} arg="dataset" value={name} options={datasetOptions} />
	{/snippet}
</Story>

<Story
	name="Without the preview, only public sources can be selected"
	args={{ repos: [{ ...alpha, private: true }, beta] }}
	parameters={{ auth: { respond } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() =>
			expect(canvas.getByRole("checkbox", { name: `Select ${beta.fullName}` })).toBeEnabled()
		);
		await expect(canvas.queryByTitle(alpha.fullName)).not.toBeInTheDocument();
		await userEvent.click(canvas.getByRole("button", { name: `Edit ${beta.fullName}` }));
		await expect(
			canvas.queryByRole("switch", { name: "Private on Tangled" })
		).not.toBeInTheDocument();
	}}
/>
