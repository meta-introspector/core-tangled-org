<script lang="ts">
	import type { Did } from "@atcute/lexicons/syntax";
	import { goto } from "$app/navigation";
	import { gitTarget } from "#lib/api/gitclient.ts";
	import { commitAtRef } from "#lib/api/knotmirror.ts";
	import { FULL_HASH_RE } from "#lib/api/rawCommit.ts";
	import { isMarkdownFile } from "#lib/markup/index.ts";
	import { repoMarkupContext } from "#lib/markup/pageContext.ts";
	import Bones from "#lib/components/ui/Bones.svelte";
	import blobCode from "#lib/bones/repo-blobview--code-file.bones.json";
	import blobMarkdown from "#lib/bones/repo-blobview--markdown-skeleton-fixture.bones.json";
	import BlobView from "#lib/components/repo/BlobView.svelte";
	import { blobHref, rawBlobHref } from "#lib/components/repo/urls.ts";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import PageTitle from "#lib/components/seo/PageTitle.svelte";
	import { ifPublic } from "#lib/api/public.ts";
	import { fileCard } from "#lib/seo/og.ts";

	let { data } = $props();

	const toPermalink = async (): Promise<void> => {
		const repo = await data.repo;
		const blob = await data.blob;
		if (FULL_HASH_RE.test(blob.ref)) return;
		const git = gitTarget(data.publicConfig, repo, fetch);
		const commit = await commitAtRef(git.ctx, git.repo, blob.ref);
		if (!commit) return;
		const href = blobHref(repo.ownerHandle, repo.name, commit.oid, blob.path);
		// eslint-disable-next-line svelte/no-navigation-without-resolve
		await goto(`${href}${location.search}${location.hash}`, { replace: true, reset: false });
	};

	const onkeydown = (event: KeyboardEvent): void => {
		const { target } = event;
		const typing =
			target instanceof HTMLElement &&
			(target.isContentEditable || target.closest("input, textarea, select") !== null);
		if (event.key !== "y" || event.repeat || event.defaultPrevented || typing) return;
		if (event.ctrlKey || event.metaKey || event.altKey) return;
		event.preventDefault();
		void toPermalink();
	};
</script>

<svelte:window {onkeydown} />

<Pending>
	{#snippet skeleton()}
		<Bones capture={isMarkdownFile(data.path) ? blobMarkdown : blobCode} />
	{/snippet}
	{@const repo = await data.repo}
	{@const blob = await data.blob}
	{@const title = `${blob.path} at ${blob.ref} · ${repo.ownerHandle}/${repo.name} · Tangled`}
	{#if ifPublic(repo)}
		<Meta
			{title}
			description={`${blob.path} in ${repo.ownerHandle}/${repo.name} on Tangled.`}
			image={fileCard(repo, blob, data.publicConfig.ogreUrl)}
			noindex={FULL_HASH_RE.test(blob.ref)}
		/>
	{:else}
		<PageTitle {title} />
	{/if}
	<BlobView
		ownerHandle={repo.ownerHandle}
		repoName={repo.name}
		rawHref={rawBlobHref(repo.ownerHandle, repo.name, blob.ref, blob.path)}
		{blob}
		markup={repoMarkupContext(
			`${repo.ownerHandle}/${repo.name}`,
			blob.ref,
			blob.path.slice(0, Math.max(0, blob.path.lastIndexOf("/")))
		)}
		blameSource={{
			bobbinUrl: data.publicConfig.bobbinUrl,
			repoDid: repo.repoDid as Did
		}}
	/>
</Pending>
