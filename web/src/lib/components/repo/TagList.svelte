<script lang="ts">
	import { resolve } from "$app/paths";
	import Box from "$icon/box";
	import { formatBytes } from "#lib/api/blob.ts";
	import { rkeyFromUri } from "#lib/api/uri.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import RowLink from "#lib/components/ui/RowLink.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import { clickableRow, rowLink } from "#lib/components/ui/clickableRow.ts";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import { pluralize } from "#lib/format.ts";
	import type { TagSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		tags: TagSummary[];
	}

	let { ownerHandle, repoName, tags }: Props = $props();

	const MAX_ARTIFACTS = 3;
	const TAIL = 16;

	const splitName = (name: string): [string, string] => {
		const from = Math.max(name.length - TAIL, 0);
		const cut = name.slice(from).search(/[-_ .]/);
		const at = cut >= 0 && from > 0 ? from + cut + 1 : from;
		return [name.slice(0, at), name.slice(at)];
	};

	const base = $derived(`/${ownerHandle}/${repoName}`);
	const tagHref = (tag: TagSummary) =>
		resolve(`${base}/tags/${encodeURIComponent(tag.name)}` as "/");
	const artifacts = $derived(tags[0]?.artifacts ?? []);
	const shown = $derived(artifacts.length > 0 ? tags.slice(0, 1) : tags);
	const hidden = $derived(artifacts.length - MAX_ARTIFACTS);
</script>

<div class="@container flex flex-col gap-sm">
	{#each shown as tag, index (tag.name)}
		<div
			class={clickableRow({
				class: "-my-1 flex min-w-0 items-center gap-xs rounded-md px-1.5 py-1"
			})}
			{@attach rowLink}
		>
			<RowLink href={tagHref(tag)} class="truncate" title={tag.name}>
				{tag.name}
			</RowLink>
			{#if tag.when}
				<Separator
					variant="dot"
					class="shrink-0 text-foreground-subtle! @max-[16rem]:hidden"
				/>
				<TimeAgo
					value={tag.when}
					class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted @max-[16rem]:hidden"
				/>
			{/if}
			{#if index === 0}
				<Tag color="inset" class="shrink-0">Latest</Tag>
			{/if}
		</div>
	{/each}
	{#if artifacts.length > 0}
		<ul data-testid="tagListArtifacts" class="flex flex-col">
			{#each artifacts.slice(0, MAX_ARTIFACTS) as artifact (artifact.uri)}
				{@const [head, tail] = splitName(artifact.name)}
				<li
					class={clickableRow({
						class: "flex min-w-0 items-center gap-xs rounded-md px-1.5 py-2xs"
					})}
					{@attach rowLink}
				>
					<Box class="size-4 shrink-0 text-foreground-muted" aria-hidden="true" />
					<RowLink
						href={resolve(`${base}/artifacts/${rkeyFromUri(artifact.uri)}` as "/")}
						download={artifact.name}
						title={artifact.name}
						class="flex min-w-0 flex-1"
					>
						<span class="truncate">{head}</span>
						<span class="max-w-2/3 shrink-0 truncate whitespace-pre">{tail}</span>
					</RowLink>
					<span
						class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted tabular-nums"
					>
						{formatBytes(artifact.size)}
					</span>
				</li>
			{/each}
		</ul>
		{#if hidden > 0}
			<Button
				variant="ghost"
				size="small"
				href={tagHref(tags[0])}
				class="-my-1 self-start px-1.5 text-foreground-muted"
			>
				{pluralize(hidden, "more artifact", "more artifacts")}
			</Button>
		{/if}
	{/if}
</div>
