<script module lang="ts">
	import { tv } from "tailwind-variants";

	const treeRow = tv({
		slots: {
			row: "pt-1",
			label: "inline-flex items-center gap-2",
			icon: "size-4 shrink-0 text-foreground-placeholder",
			name: "truncate text-foreground-default",
			children: "ml-1 border-l border-transparent pl-2"
		},
		variants: {
			kind: {
				dir: { row: "cursor-pointer list-none" },
				file: { row: "flex items-center gap-2", name: "no-underline hover:underline" }
			}
		}
	});

	interface TreeDir {
		type: "dir";
		name: string;
		path: string;
		children: TreeNode[];
	}

	interface TreeFile {
		type: "file";
		name: string;
		path: string;
	}

	type TreeNode = TreeDir | TreeFile;

	const buildTree = (paths: string[]): TreeNode[] => {
		const roots: TreeNode[] = [];
		const dirs: Record<string, TreeDir> = Object.create(null);
		for (const path of paths) {
			const parts = path.split("/");
			let siblings = roots;
			let prefix = "";
			for (const dir of parts.slice(0, -1)) {
				prefix = prefix ? `${prefix}/${dir}` : dir;
				let node = dirs[prefix];
				if (!node) {
					node = { type: "dir", name: dir, path: prefix, children: [] };
					dirs[prefix] = node;
					siblings.push(node);
				}
				siblings = node.children;
			}
			siblings.push({ type: "file", name: parts.at(-1) ?? path, path });
		}
		return roots;
	};
</script>

<script lang="ts">
	import File from "$icon/file";
	import Folder from "$icon/folder";
	import FolderOpen from "$icon/folder-open";

	interface Props {
		// full slash-separated paths. anchors point at `#file-<path>`
		files: { name: string }[];
	}

	let { files }: Props = $props();

	const tree = $derived(buildTree(files.map((file) => file.name)));

	let closed = $state<Record<string, boolean>>({});

	const dir = treeRow({ kind: "dir" });
	const file = treeRow({ kind: "file" });
</script>

{#snippet nodes(list: TreeNode[])}
	{#each list as node (node.path)}
		{#if node.type === "dir"}
			{@const open = !closed[node.path]}
			<details {open} ontoggle={(e) => (closed[node.path] = !e.currentTarget.open)}>
				<summary class={dir.row()}>
					<span class={dir.label()}>
						{#if open}
							<FolderOpen class={dir.icon()} aria-hidden="true" />
						{:else}
							<Folder class={dir.icon()} aria-hidden="true" />
						{/if}
						<span class={dir.name()}>{node.name}</span>
					</span>
				</summary>
				<div class={dir.children()}>
					{@render nodes(node.children)}
				</div>
			</details>
		{:else}
			<div class={file.row()}>
				<File class={file.icon()} aria-hidden="true" />
				<a href="#file-{node.path}" class={file.name()}>
					{node.name}
				</a>
			</div>
		{/if}
	{/each}
{/snippet}

{@render nodes(tree)}
