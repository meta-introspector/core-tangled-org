<script lang="ts">
	import { resolve } from "$app/paths";
	import Box from "$icon/box";
	import { formatBytes } from "#lib/api/blob.ts";
	import { rkeyFromUri } from "#lib/api/uri.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import { createArtifactDownload } from "#lib/components/repo/artifactDownload.svelte.ts";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import { pluralize } from "#lib/format.ts";
	import type { RepoInfo, TagSummary } from "#lib/components/repo/types.ts";

	interface Props {
		ownerHandle: string;
		repoName: string;
		tags: TagSummary[];
		repo?: Pick<RepoInfo, "knot" | "private" | "repoDid">;
	}

	let { ownerHandle, repoName, tags, repo }: Props = $props();

	const download = createArtifactDownload(getAuth(), () => repo);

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
		<div class="flex min-w-0 items-center gap-xs px-1.5">
			<a
				href={tagHref(tag)}
				class="truncate text-foreground-default no-underline hover:underline"
				title={tag.name}
			>
				{tag.name}
			</a>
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
				<li>
					<a
						href={resolve(`${base}/artifacts/${rkeyFromUri(artifact.uri)}` as "/")}
						onclick={(event) => download.click(event, artifact)}
						download={artifact.name}
						title={artifact.name}
						class="group flex min-w-0 items-center gap-xs px-1.5 py-2xs text-foreground-default no-underline hover:no-underline"
					>
						<Box class="size-4 shrink-0 text-foreground-muted" aria-hidden="true" />
						<span class="flex min-w-0 flex-1 group-hover:underline">
							<span class="truncate">{head}</span>
							<span class="max-w-2/3 shrink-0 truncate whitespace-pre">{tail}</span>
						</span>
						<span
							class="shrink-0 typography-paragraph-small whitespace-nowrap text-foreground-muted tabular-nums"
						>
							{formatBytes(artifact.size)}
						</span>
					</a>
				</li>
			{/each}
		</ul>
		<ErrorAlert label={download.error} />
		{#if hidden > 0}
			<a
				href={tagHref(tags[0])}
				class="px-1.5 typography-paragraph-small text-foreground-muted no-underline hover:underline"
			>
				{pluralize(hidden, "more artifact", "more artifacts")}
			</a>
		{/if}
	{/if}
</div>
