<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import GitHubImporterFixture from "#lib/components/import/GitHubImporterFixture.svelte";

	const { Story } = defineMeta({
		title: "Import/GitHubImporter",
		component: GitHubImporterFixture,
		tags: ["autodocs"]
	});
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
	const respond = (pathname: string) => {
		if (pathname.includes("getServiceAuth")) return Response.json({ token: "fixture-jwt" });
		if (pathname.includes("listTasks")) return Response.json({ tasks: [earlierTask] });
		return Promise.reject(new Error("fixture write rejected"));
	};
</script>

<Story
	name="Bulk failures surface the reason"
	parameters={{ auth: { respond } }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() =>
			expect(canvas.getByRole("checkbox", { name: "Select ada/alpha" })).toBeEnabled()
		);
		await expect(canvas.getByTitle("ada/alpha")).toHaveTextContent("alpha");
		await userEvent.click(canvas.getByRole("checkbox", { name: "Select ada/alpha" }));
		await userEvent.click(canvas.getByRole("checkbox", { name: "Select ada/beta" }));
		await waitFor(() =>
			expect(canvas.getByRole("button", { name: /migrate 2 repositories/i })).toBeEnabled()
		);
		await userEvent.click(canvas.getByRole("button", { name: /migrate 2 repositories/i }));
		await waitFor(() => expect(canvas.getAllByText("Failed")).toHaveLength(2));
	}}
/>
