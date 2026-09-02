<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, waitFor } from "storybook/test";
	import type { FileContentsResult, PullDiffFile } from "$lib/api/pullDiff";
	import PullDiffFileCard from "$lib/components/repo/pulls/PullDiffFileCard.svelte";

	const textFile: PullDiffFile = {
		key: "src/lib/notifications.svelte.ts→src/lib/notifications.svelte.ts",
		name: "src/lib/notifications.svelte.ts",
		kind: "changed",
		stat: { insertions: 5, deletions: 2 },
		lines: 12
	};

	const renamedFile: PullDiffFile = {
		key: "src/lib/api/notifs.ts→src/lib/api/notifications.ts",
		name: "src/lib/api/notifications.ts",
		oldName: "src/lib/api/notifs.ts",
		kind: "renamed",
		stat: { insertions: 3, deletions: 1 },
		lines: 8
	};

	const binaryFile: PullDiffFile = {
		key: "static/notification-bell.png→static/notification-bell.png",
		name: "static/notification-bell.png",
		kind: "changed",
		stat: { insertions: 0, deletions: 0 },
		lines: 0,
		note: "This is a binary file and will not be displayed."
	};

	const largeFile: PullDiffFile = {
		key: "src/lib/large.ts→src/lib/large.ts",
		name: "src/lib/large.ts",
		kind: "changed",
		stat: { insertions: 1000, deletions: 500 },
		lines: 2000,
		note: "This file is too large to display."
	};

	const textContents: FileContentsResult = {
		oldFile: {
			name: "src/lib/notifications.svelte.ts",
			contents: `import { getContext, setContext } from "svelte";

export const NOTIFICATIONS_KEY = Symbol("notifications");

export const createNotifications = () => {
	let unread = $state(0);

	return {
		get unread() {
			return unread;
		},
		set unread(value: number) {
			unread = value;
		}
	};
};
`
		},
		newFile: {
			name: "src/lib/notifications.svelte.ts",
			contents: `import { getContext, setContext } from "svelte";

export const NOTIFICATIONS_KEY = Symbol("notifications");

export const createNotifications = () => {
	let unread = $state(0);
	const visited = new SvelteSet<string>();

	return {
		get unread() {
			return unread;
		},
		markEntityVisited: async (uri: string) => {
			if (visited.has(uri)) return;
			visited.add(uri);
			unread = Math.max(unread - 1, 0);
		}
	};
};
`
		}
	};

	const shadowText = (canvasElement: HTMLElement) =>
		[...canvasElement.querySelectorAll("diffs-container")]
			.map((host) => host.shadowRoot?.textContent ?? "")
			.join("\n");

	type PlayContext = Pick<
		StoryContext<Record<string, unknown>>,
		"canvas" | "canvasElement" | "userEvent"
	>;

	const noop = () => {};

	const { Story } = defineMeta({
		title: "Repo/Pulls/PullDiffFileCard",
		component: PullDiffFileCard,
		tags: ["autodocs"],
		args: {
			file: textFile,
			contents: textContents,
			diffStyle: "unified",
			open: true,
			stickyTop: "page",
			observe: noop
		}
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }: PlayContext) => {
		await waitFor(() => expect(shadowText(canvasElement)).toContain("SvelteSet<string>()"));
	}}
/>

<Story
	name="Collapse toggle"
	play={async ({ canvas, canvasElement, userEvent }: PlayContext) => {
		const card = canvasElement.querySelector("details")!;
		await expect(card.open).toBe(true);
		await userEvent.click(card.querySelector("summary")!);
		await expect(card.open).toBe(false);
		await userEvent.click(card.querySelector("summary")!);
		await expect(card.open).toBe(true);
		await expect(canvas.getByText("src/lib/notifications.svelte.ts")).toBeInTheDocument();
	}}
/>

<Story
	name="Renamed file"
	args={{
		file: renamedFile,
		contents: {
			oldFile: { name: "src/lib/api/notifs.ts", contents: "export const old = true;\n" },
			newFile: {
				name: "src/lib/api/notifications.ts",
				contents: "export const fresh = true;\n"
			}
		}
	}}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("src/lib/api/notifications.ts")).toBeInTheDocument();
	}}
/>

<Story
	name="Binary file"
	args={{
		file: binaryFile,
		contents: undefined
	}}
	play={async ({ canvas }: PlayContext) => {
		await expect(
			canvas.getByText("This is a binary file and will not be displayed.")
		).toBeInTheDocument();
	}}
/>

<Story
	name="Large file"
	args={{
		file: largeFile,
		contents: undefined
	}}
	play={async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("This file is too large to display.")).toBeInTheDocument();
	}}
/>

<Story
	name="Loading state"
	args={{
		file: textFile,
		contents: undefined
	}}
	play={async ({ canvasElement }: PlayContext) => {
		await waitFor(() => {
			const loader = canvasElement.querySelector("svg[aria-hidden='true']");
			expect(loader).toBeInTheDocument();
		});
	}}
/>
