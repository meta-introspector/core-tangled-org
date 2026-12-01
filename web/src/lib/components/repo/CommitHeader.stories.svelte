<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import type { CommitDetail } from "#lib/api/repo.ts";
	import CommitHeader from "#lib/components/repo/CommitHeader.svelte";
	import { pipelinesByCommitHash } from "#fixtures/pipelines.ts";
	import type { PlayContext } from "#storybook/play.ts";

	const fullCommit: CommitDetail = {
		hash: "0123456789abcdef0123456789abcdef01234567",
		shortHash: "01234567",
		subject: "add a storybook fixture",
		body: "the appview shows the body directly, no expander.\n\nit keeps line breaks too.",
		authorName: "alice",
		authorEmail: "alice@tangled.org",
		authorWhen: "2026-07-28T09:00:00Z",
		committerName: "cheri",
		committerEmail: "cheri@example.test",
		committerWhen: "2026-07-28T10:00:00Z",
		// the api layer already dedupes repeated trailers
		coAuthors: [{ name: "riley", email: "riley@example.test" }]
	};

	const minimalCommit: CommitDetail = {
		hash: "abcdef0123456789abcdef0123456789abcdef01",
		shortHash: "abcdef01",
		subject: "document the repository view",
		body: "",
		authorName: "alice",
		authorEmail: "alice@tangled.org",
		authorWhen: "2026-07-27T09:00:00Z",
		committerName: "alice",
		committerEmail: "alice@tangled.org",
		committerWhen: "2026-07-27T09:00:00Z",
		coAuthors: []
	};

	const noEmails: CommitDetail = {
		...minimalCommit,
		subject: "signed off without an address",
		authorEmail: "",
		committerEmail: ""
	};

	const fullMetadata = async ({
		canvas,
		canvasElement
	}: PlayContext<"canvas" | "canvasElement">) => {
		await expect(
			canvas.getAllByRole("button").map((b) => b.getAttribute("aria-label"))
		).toEqual(["Copy SHA 01234567", "Copy change ID kqpuwoxz"]);
		await expect(canvas.getByText(/the appview shows the body directly/)).toBeVisible();
		await expect(canvas.getByText(/it keeps line breaks too/)).toBeVisible();

		const author = canvas.getByRole("link", { name: "alice's avatar alice" });
		await expect(author).toHaveAttribute("href", "mailto:alice@tangled.org");
		await expect(canvasElement.querySelector("svg")).not.toBeNull();

		await expect(canvas.getAllByText("Co-author")).toHaveLength(1);
		await expect(canvas.getByRole("link", { name: "riley's avatar riley" })).toHaveAttribute(
			"href",
			"mailto:riley@example.test"
		);
		await expect(canvas.getByText("Committer")).toBeVisible();
		await expect(canvas.getByText("cheri")).toBeVisible();

		await expect(canvas.getByText(/\(.*2026.*\)/)).toBeInTheDocument();

		await expect(canvas.getByText("Change ID")).toBeVisible();

		// anchored so the commit's own hash doesn't match too
		const parent = canvas.getByRole("link", { name: /^abcdef01/ });
		await expect(parent).toHaveAttribute(
			"href",
			"/alice/tangled/commit/abcdef0123456789abcdef0123456789abcdef01"
		);
	};

	const showsRefs = async ({ canvas }: PlayContext) => {
		await expect(await canvas.findByText("main")).toBeVisible();
		await expect(canvas.getByText("v1.0.0")).toBeVisible();
	};

	const hidesAbsentRows = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("Author")).toBeVisible();
		await expect(canvas.queryByText("Committer")).toBeNull();
		await expect(canvas.queryByText("Parent")).toBeNull();
		await expect(canvas.queryByText("Change ID")).toBeNull();
		await expect(
			canvas.getAllByRole("button").map((b) => b.getAttribute("aria-label"))
		).toEqual(["Copy SHA abcdef01"]);
	};

	const showsEveryParent = async ({ canvas }: PlayContext) => {
		await expect(canvas.getAllByText("Parent")).toHaveLength(2);
		await expect(canvas.getByRole("link", { name: /^abcdef01/ })).toHaveAttribute(
			"href",
			"/alice/tangled/commit/abcdef0123456789abcdef0123456789abcdef01"
		);
		await expect(canvas.getByRole("link", { name: /^fedcba98/ })).toHaveAttribute(
			"href",
			"/alice/tangled/commit/fedcba9876543210fedcba9876543210fedcba98"
		);
	};

	const namesStayWithoutMailto = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("alice")).toBeVisible();
		await expect(canvas.queryByRole("link", { name: "alice" })).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Repo/CommitHeader",
		component: CommitHeader,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			commit: fullCommit,
			parents: ["abcdef0123456789abcdef0123456789abcdef01"],
			changeId: "kqpuwoxzrnvs"
		}
	});
</script>

<Story name="Full metadata" play={fullMetadata} />

<Story
	name="Pipeline status"
	args={{
		pipelineStatuses: pipelinesByCommitHash([fullCommit.hash])
	}}
/>

<Story name="Refs" args={{ refNames: Promise.resolve(["main", "v1.0.0"]) }} play={showsRefs} />

<Story
	name="Merge commit"
	args={{
		parents: [
			"abcdef0123456789abcdef0123456789abcdef01",
			"fedcba9876543210fedcba9876543210fedcba98"
		]
	}}
	play={showsEveryParent}
/>

<Story
	name="Minimal commit"
	args={{ commit: minimalCommit, parents: [], changeId: "" }}
	play={hidesAbsentRows}
/>

<Story
	name="No emails"
	args={{ commit: noEmails, parents: [], changeId: "" }}
	play={namesStayWithoutMailto}
/>
